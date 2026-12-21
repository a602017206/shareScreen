//! 节点编排层：统一聚合 `core`、`net`、`input`、`dnd`，为 `src-tauri` 提供唯一业务入口。
//!
//! 约束：`src-tauri` 只依赖本 crate，不直接触碰底层网络或平台捕获细节。

pub mod remote;

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use sharescreen_core::focus::{FocusMachine, ScreenSize};
use sharescreen_core::{AppConfig, ClusterState, LayoutGraph, normalize_locale};
use sharescreen_input::{InputError, PlatformInput};
use sharescreen_net::NetError;
use sharescreen_net::discovery::DiscoveryService;
use sharescreen_net::identity::IdentityStore;
use sharescreen_net::session::SessionManager;
use sharescreen_proto::input::{InputEvent, InputKind};
use sharescreen_proto::remote::{RemoteDesktopStatus, RemoteInputEvent, RemoteQualityPreset};
use sharescreen_proto::transfer::{ConflictPolicy, TransferProgress, TransferState};
use sharescreen_proto::{
    AppInfo, ClusterSnapshot, ControlMessage, DEFAULT_PORT, DeviceSummary, DisplayInfo,
    FocusSwitchPolicy, LayoutSnapshot, PlatformStatus, Side,
};
use sharescreen_transfer::{ProgressCallback, receive_file_over_stream};
use thiserror::Error;
use tokio::sync::{Notify, mpsc};
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

use crate::remote::{RemoteCoordinator, RemoteFrameUiHandler};

/// 本地捕获回调向异步发送任务投递动作的有界队列长度。
const CAPTURE_DISPATCH_CAPACITY: usize = 512;

/// 节点运行与操作错误。
#[derive(Debug, Error)]
pub enum NodeError {
    /// 读写本地配置或布局文件失败。
    #[error("读写配置失败: {0}")]
    ConfigIo(#[from] std::io::Error),
    /// 配置序列化或反序列化失败。
    #[error("配置格式无效: {0}")]
    ConfigFormat(#[from] serde_json::Error),
    /// 网络、证书或配对会话错误。
    #[error("{0}")]
    Net(#[from] NetError),
    /// 平台输入捕获或注入失败。
    #[error("{0}")]
    Input(#[from] InputError),
    /// 参数校验失败（例如无效邻居或非法方向）。
    #[error("参数无效: {0}")]
    InvalidArgument(String),
}

enum DispatchAction {
    SendInput(String, InputEvent),
    FocusChanged(String),
}

/// 本机节点运行时状态。
pub struct Node {
    config_path: PathBuf,
    layout_path: PathBuf,
    config: RwLock<AppConfig>,
    identity: Arc<IdentityStore>,
    cluster: Arc<RwLock<ClusterState>>,
    layout: Arc<RwLock<LayoutGraph>>,
    focus: Arc<Mutex<FocusMachine>>,
    input: Arc<PlatformInput>,
    displays: Vec<DisplayInfo>,
    discovery: DiscoveryService,
    sessions: Arc<SessionManager>,
    remote: Arc<RemoteCoordinator>,
    transfers: Arc<RwLock<BTreeMap<String, TransferProgress>>>,
    dispatch_tx: mpsc::Sender<DispatchAction>,
    input_wanted: AtomicBool,
    input_running: AtomicBool,
    runtime: tokio::runtime::Handle,
    on_change: Arc<Notify>,
    shutdown: CancellationToken,
}

impl Node {
    /// 初始化身份、枚举真实显示器、启动 QUIC 会话监听、局域网发现与输入编排。
    ///
    /// 必须在 Tokio 运行时上下文中调用。
    ///
    /// # Errors
    /// 身份目录创建、自签证书生成或 QUIC 端口绑定失败时返回 [`NodeError`]。
    pub fn start(config_dir: Option<PathBuf>) -> Result<Arc<Self>, NodeError> {
        Self::start_with_port(config_dir, DEFAULT_PORT)
    }

    /// 以指定首选端口启动节点（传 `0` 使用随机端口，便于集成测试）。
    ///
    /// # Errors
    /// 身份加载或 QUIC 监听启动失败时返回 [`NodeError`]。
    pub fn start_with_port(
        config_dir: Option<PathBuf>,
        preferred_port: u16,
    ) -> Result<Arc<Self>, NodeError> {
        let base_dir = config_dir.unwrap_or_else(|| std::env::temp_dir().join("sharescreen-node"));
        let config_path = base_dir.join("config.json");
        let layout_path = base_dir.join("layout.json");
        let config = load_json_best_effort::<AppConfig>(&config_path).unwrap_or_default();
        let initial_layout = load_json_best_effort::<LayoutGraph>(&layout_path).unwrap_or_default();

        let self_name = detect_device_name();
        let identity = Arc::new(IdentityStore::load_or_create(
            &base_dir.join("identity"),
            &self_name,
        )?);

        let input = Arc::new(PlatformInput::new());
        let displays = input.displays();
        let (screen_w, screen_h) = input.screen_size();

        let cluster = Arc::new(RwLock::new(ClusterState::new(
            identity.device_id(),
            identity.name(),
            std::env::consts::OS,
            identity.fingerprint(),
            displays.clone(),
        )));
        let layout = Arc::new(RwLock::new(initial_layout));
        let focus = Arc::new(Mutex::new(FocusMachine::new(
            identity.device_id(),
            ScreenSize {
                width: screen_w,
                height: screen_h,
            },
        )));

        let on_change = Arc::new(Notify::new());
        let sessions = SessionManager::start(
            preferred_port,
            identity.clone(),
            cluster.clone(),
            displays.clone(),
            on_change.clone(),
        )?;
        let discovery = DiscoveryService::start(
            identity.device_id().to_owned(),
            identity.name().to_owned(),
            identity.fingerprint().to_owned(),
            sessions.port(),
            on_change.clone(),
        );

        let (dispatch_tx, dispatch_rx) = mpsc::channel(CAPTURE_DISPATCH_CAPACITY);
        let shutdown = CancellationToken::new();
        let remote = RemoteCoordinator::start(
            sessions.clone(),
            input.clone(),
            displays.clone(),
            on_change.clone(),
            shutdown.clone(),
        );

        let node = Arc::new(Self {
            config_path,
            layout_path,
            config: RwLock::new(config),
            identity,
            cluster,
            layout,
            focus,
            input,
            displays,
            discovery,
            sessions: sessions.clone(),
            remote,
            transfers: Arc::new(RwLock::new(BTreeMap::new())),
            dispatch_tx,
            input_wanted: AtomicBool::new(false),
            input_running: AtomicBool::new(false),
            runtime: tokio::runtime::Handle::current(),
            on_change: on_change.clone(),
            shutdown,
        });

        // 挂载远端输入接收处理（在独立任务内校验 epoch 并注入本机）。
        let input_node = node.clone();
        sessions.set_input_handler(Arc::new(move |from_id, ev| {
            input_node.handle_remote_input(&from_id, &ev);
        }));

        // 挂载远端布局同步接收处理。
        let layout_node = node.clone();
        sessions.set_layout_handler(Arc::new(move |snapshot| {
            layout_node.apply_remote_layout(snapshot);
        }));

        // 挂载入站文件传输流接收处理（在独立 QUIC 流上落盘，不阻塞键鼠）。
        let file_node = node.clone();
        sessions.set_file_handler(Arc::new(move |from_id, mut send, mut recv| {
            let n = file_node.clone();
            tokio::spawn(async move {
                let download_dir = n.effective_download_dir();
                let policy = n.conflict_policy();
                let cb_node = n.clone();
                let cb: ProgressCallback = Box::new(move |prog| {
                    cb_node.record_transfer_progress(prog);
                });
                if let Err(err) = receive_file_over_stream(
                    &mut send,
                    &mut recv,
                    &from_id,
                    &download_dir,
                    policy,
                    &cb,
                )
                .await
                {
                    warn!(from = %from_id, error = %err, "接收跨机文件失败");
                }
            });
        }));

        // 启动异步派发协程（把钩子线程产生的网络发送和 UI 通知移出回调热路径）。
        let dispatch_node = node.clone();
        tokio::spawn(async move {
            dispatch_node.run_dispatch_loop(dispatch_rx).await;
        });

        // 启动自动重连与集群成员屏幕尺寸/角色同步循环。
        let bg_node = node.clone();
        tokio::spawn(async move {
            bg_node.background_loop().await;
        });

        Ok(node)
    }

    /// 返回状态变更通知器，供桌面壳订阅并推送前端事件与刷新托盘。
    #[must_use]
    pub fn on_change(&self) -> Arc<Notify> {
        self.on_change.clone()
    }

    /// 注册远程桌面视频帧渲染回调（供桌面壳向前端推送画面）。
    pub fn set_remote_frame_handler(&self, handler: RemoteFrameUiHandler) {
        self.remote.set_frame_handler(handler);
    }

    /// 返回当前远程桌面状态快照。
    #[must_use]
    pub fn remote_status(&self) -> RemoteDesktopStatus {
        self.remote.status()
    }

    /// 请求观看指定在线设备的远程桌面。
    ///
    /// # Errors
    /// 目标设备离线、未配对或发送控制指令失败时返回 [`NodeError`]。
    pub fn start_remote_desktop(
        &self,
        peer_id: &str,
        display_id: Option<u32>,
        preset: RemoteQualityPreset,
    ) -> Result<RemoteDesktopStatus, NodeError> {
        let cluster = self
            .cluster
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let member = cluster
            .members()
            .into_iter()
            .find(|m| m.device_id == peer_id)
            .ok_or_else(|| NodeError::InvalidArgument("目标设备未连接或不在集群中".to_owned()))?;
        drop(cluster);
        self.remote
            .start_viewer(peer_id, &member.name, member.displays, display_id, preset)
    }

    /// 切换远程桌面目标显示器或画质档位。
    ///
    /// # Errors
    /// 当前未处于远程桌面会话时返回 [`NodeError`]。
    pub fn adjust_remote_desktop(
        &self,
        display_id: Option<u32>,
        preset: Option<RemoteQualityPreset>,
    ) -> Result<RemoteDesktopStatus, NodeError> {
        self.remote.adjust_viewer(display_id, preset)
    }

    /// 停止当前远程桌面会话。
    pub fn stop_remote_desktop(&self) -> RemoteDesktopStatus {
        self.remote.stop_viewer()
    }

    /// 发送远程桌面窗口内鼠标/键盘事件到被控端。
    ///
    /// # Errors
    /// 远程桌面未连接或发送失败时返回 [`NodeError`]。
    pub fn send_remote_input(&self, event: RemoteInputEvent) -> Result<(), NodeError> {
        self.remote.send_input(event)
    }

    /// 开启或关闭跨机剪贴板文本同步。
    pub fn set_clipboard_sync(&self, enabled: bool) -> RemoteDesktopStatus {
        self.remote.set_clipboard_sync(enabled)
    }

    /// 检查本机是否具备系统屏幕录制权限。
    #[must_use]
    pub fn has_screen_capture_permission(&self) -> bool {
        sharescreen_capture::has_screen_capture_permission()
    }

    /// 请求本机系统屏幕录制权限。
    #[must_use]
    pub fn request_screen_capture_permission(&self) -> bool {
        sharescreen_capture::request_screen_capture_permission()
    }

    /// 停止本地捕获、全部后台发现、自动重连与 QUIC 会话任务。
    pub fn stop(&self) {
        self.input_wanted.store(false, Ordering::SeqCst);
        self.stop_capture_internal();
        self.shutdown.cancel();
        self.discovery.stop();
        self.sessions.stop();
    }

    /// 返回应用基础信息快照。
    #[must_use]
    pub fn app_info(&self) -> AppInfo {
        AppInfo {
            name: "局域网键鼠共享".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            platform: std::env::consts::OS.to_owned(),
            locale: self.locale(),
            description: "仅局域网 · 键鼠共享 · 跨机拖拽".to_owned(),
        }
    }

    /// 返回当前平台能力状态。
    #[must_use]
    pub fn platform_status(&self) -> PlatformStatus {
        let mut status = sharescreen_input::current_platform_status();
        status.drag_drop_ready = sharescreen_dnd::is_ready();
        status
    }

    /// 返回本机显示器几何信息列表（主屏优先）。
    #[must_use]
    pub fn displays(&self) -> Vec<DisplayInfo> {
        self.displays.clone()
    }

    /// 读取当前界面语言。
    #[must_use]
    pub fn locale(&self) -> String {
        let guard = self
            .config
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.locale.clone()
    }

    /// 更新并持久化界面语言，返回规范化后的语言标识。
    ///
    /// # Errors
    /// 写入本地配置文件失败时返回 [`NodeError::ConfigIo`] 或 [`NodeError::ConfigFormat`]。
    pub fn set_locale(&self, raw_locale: &str) -> Result<String, NodeError> {
        let normalized = normalize_locale(raw_locale).to_owned();
        let snapshot = {
            let mut guard = self
                .config
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.locale.clone_from(&normalized);
            guard.clone()
        };
        save_json(&self.config_path, &snapshot)?;
        Ok(normalized)
    }

    /// 返回集群状态快照。
    #[must_use]
    pub fn cluster_status(&self) -> ClusterSnapshot {
        let (code, expiry, active) = self.sessions.pairing_status();
        let (policy, hotkey) = {
            let cfg = self
                .config
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (cfg.focus_policy, cfg.claim_hotkey.clone())
        };
        let guard = self
            .cluster
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.snapshot(
            self.sessions.port(),
            code,
            active,
            expiry,
            sharescreen_input::check_input_permission(),
            self.input_running.load(Ordering::SeqCst),
            policy,
            hotkey,
        )
    }

    /// 合并本机、集群成员、局域网发现与已信任列表，导出设备视图。
    #[must_use]
    pub fn list_devices(&self) -> Vec<DeviceSummary> {
        let connected: HashSet<String> = self.sessions.connected_ids().into_iter().collect();
        let mut by_id: BTreeMap<String, DeviceSummary> = BTreeMap::new();

        let self_id = self.identity.device_id().to_owned();
        by_id.insert(
            self_id.clone(),
            DeviceSummary {
                device_id: self_id.clone(),
                name: self.identity.name().to_owned(),
                host: "127.0.0.1".to_owned(),
                port: self.sessions.port(),
                os: std::env::consts::OS.to_owned(),
                online: true,
                trusted: true,
                connected: true,
                source: "self".to_owned(),
                fingerprint: self.identity.fingerprint().to_owned(),
                is_self: true,
            },
        );

        let members = {
            let guard = self
                .cluster
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.members()
        };
        for m in members {
            if m.device_id == self_id {
                continue;
            }
            let is_conn = connected.contains(&m.device_id);
            let trusted = self.identity.is_trusted(&m.fingerprint);
            by_id.insert(
                m.device_id.clone(),
                DeviceSummary {
                    device_id: m.device_id,
                    name: m.name,
                    host: String::new(),
                    port: 0,
                    os: m.os,
                    online: m.online || is_conn,
                    trusted,
                    connected: is_conn,
                    source: String::new(),
                    fingerprint: m.fingerprint,
                    is_self: false,
                },
            );
        }

        for peer in self.discovery.peers() {
            let is_conn = connected.contains(&peer.device_id);
            let entry = by_id
                .entry(peer.device_id.clone())
                .or_insert_with(|| DeviceSummary {
                    device_id: peer.device_id.clone(),
                    name: peer.name.clone(),
                    host: peer.host.clone(),
                    port: peer.port,
                    os: String::new(),
                    online: true,
                    trusted: false,
                    connected: is_conn,
                    source: peer.source.clone(),
                    fingerprint: peer.fingerprint.clone(),
                    is_self: false,
                });
            if entry.name.is_empty() {
                entry.name = peer.name;
            }
            entry.host = peer.host;
            entry.port = peer.port;
            if entry.fingerprint.is_empty() {
                entry.fingerprint = peer.fingerprint;
            }
            entry.source = peer.source;
            entry.trusted = self.identity.is_trusted(&entry.fingerprint);
            entry.connected = is_conn;
            entry.online = true;
        }

        for trusted in self.identity.trusted_list() {
            let is_conn = connected.contains(&trusted.device_id);
            let entry = by_id
                .entry(trusted.device_id.clone())
                .or_insert_with(|| DeviceSummary {
                    device_id: trusted.device_id.clone(),
                    name: trusted.name.clone(),
                    host: trusted.last_host.clone().unwrap_or_default(),
                    port: trusted.last_port.unwrap_or(0),
                    os: String::new(),
                    online: is_conn,
                    trusted: true,
                    connected: is_conn,
                    source: if trusted.last_host.is_some() {
                        "direct".to_owned()
                    } else {
                        String::new()
                    },
                    fingerprint: trusted.fingerprint.clone(),
                    is_self: false,
                });
            if entry.name.is_empty() {
                entry.name = trusted.name;
            }
            if entry.fingerprint.is_empty() {
                entry.fingerprint = trusted.fingerprint;
            }
            entry.trusted = true;
            entry.connected = is_conn;
        }

        by_id.into_values().collect()
    }

    /// 生成 6 位随机配对码（有效期 60 秒）并返回更新后的集群状态。
    pub fn begin_pairing(&self) -> ClusterSnapshot {
        let _ = self.sessions.begin_pairing();
        self.cluster_status()
    }

    /// 取消当前配对窗口并返回更新后的集群状态。
    pub fn cancel_pairing(&self) -> ClusterSnapshot {
        self.sessions.cancel_pairing();
        self.cluster_status()
    }

    /// 使用对方展示的 6 位配对码发起 QUIC 配对连接。
    ///
    /// # Errors
    /// 设备未在局域网中发现、配对码无效或连接失败时返回 [`NodeError`]。
    pub async fn pair_with_device(&self, device_id: &str, code: &str) -> Result<(), NodeError> {
        let trimmed = code.trim();
        if trimmed.len() < 4 {
            return Err(NodeError::InvalidArgument("请输入有效的配对码".to_owned()));
        }
        let target = self
            .discovery
            .peers()
            .into_iter()
            .find(|p| p.device_id == device_id)
            .ok_or_else(|| {
                NodeError::InvalidArgument("未发现该设备，请确认双方在同一局域网".to_owned())
            })?;
        self.sessions
            .connect(&target.host, target.port, Some(trimmed))
            .await?;
        self.after_connect_sync();
        Ok(())
    }

    /// 通过手动输入的 IP / Tailscale MagicDNS 主机名与端口直连配对。
    ///
    /// # Errors
    /// 地址为空、端口无效、配对码无效或 QUIC 连接失败时返回 [`NodeError`]。
    pub async fn pair_direct(
        &self,
        host: &str,
        port: u16,
        code: &str,
    ) -> Result<String, NodeError> {
        let trimmed_host = host.trim();
        if trimmed_host.is_empty() {
            return Err(NodeError::InvalidArgument(
                "请输入对端 IP 或 Tailscale 主机名".to_owned(),
            ));
        }
        if port == 0 {
            return Err(NodeError::InvalidArgument("请输入有效端口号".to_owned()));
        }
        let trimmed_code = code.trim();
        if trimmed_code.len() < 4 {
            return Err(NodeError::InvalidArgument("请输入有效的配对码".to_owned()));
        }
        let device_id = self
            .sessions
            .connect(trimmed_host, port, Some(trimmed_code))
            .await?;
        self.after_connect_sync();
        Ok(device_id)
    }

    /// 主动连接已配对信任的在线设备（支持局域网发现与 Tailscale/直连历史地址回退）。
    ///
    /// # Errors
    /// 设备无可用地址、尚未配对或 QUIC 拨号失败时返回 [`NodeError`]。
    pub async fn connect_device(&self, device_id: &str) -> Result<(), NodeError> {
        if let Some(target) = self
            .discovery
            .peers()
            .into_iter()
            .find(|p| p.device_id == device_id)
        {
            if !self.identity.is_trusted(&target.fingerprint) {
                return Err(NodeError::InvalidArgument("设备尚未配对".to_owned()));
            }
            self.sessions
                .connect(&target.host, target.port, None)
                .await?;
            self.after_connect_sync();
            return Ok(());
        }

        let trusted = self
            .identity
            .trusted_list()
            .into_iter()
            .find(|t| t.device_id == device_id)
            .ok_or_else(|| NodeError::InvalidArgument("设备尚未配对".to_owned()))?;
        let (Some(host), Some(port)) = (trusted.last_host, trusted.last_port) else {
            return Err(NodeError::InvalidArgument(
                "设备当前不在线或尚未记录直连地址".to_owned(),
            ));
        };
        self.sessions.connect(&host, port, None).await?;
        self.after_connect_sync();
        Ok(())
    }

    fn after_connect_sync(&self) {
        self.sync_member_screens();
        let snap = self
            .layout
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .sync_snapshot();
        self.sessions.broadcast_layout(&snap);
    }

    /// 返回当前屏幕布局快照。
    #[must_use]
    pub fn get_layout(&self) -> BTreeMap<String, BTreeMap<Side, String>> {
        let guard = self
            .layout
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.edges_snapshot()
    }

    /// 设置本机在指定方向的邻居设备，保存本地 `layout.json` 并同步到集群。
    ///
    /// # Errors
    /// 当 `neighbor_id` 为空、指向本机或写入布局文件失败时返回 [`NodeError`]。
    pub fn set_layout_neighbor(&self, neighbor_id: &str, side: Side) -> Result<(), NodeError> {
        let self_id = self.identity.device_id();
        if neighbor_id.trim().is_empty() || neighbor_id == self_id {
            return Err(NodeError::InvalidArgument("无效邻居设备".to_owned()));
        }
        let (graph_copy, sync_snap) = {
            let mut layout = self
                .layout
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            layout.set_neighbor(self_id, side, neighbor_id);
            (layout.clone(), layout.sync_snapshot())
        };
        save_json(&self.layout_path, &graph_copy)?;
        self.sessions.broadcast_layout(&sync_snap);
        self.on_change.notify_waiters();
        Ok(())
    }

    /// 清空全部布局边并同步到集群。
    pub fn clear_layout(&self) {
        let (graph_copy, sync_snap) = {
            let mut layout = self
                .layout
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            layout.clear();
            (layout.clone(), layout.sync_snapshot())
        };
        let _ = save_json(&self.layout_path, &graph_copy);
        self.sessions.broadcast_layout(&sync_snap);
        self.on_change.notify_waiters();
    }

    /// 启用本机键鼠捕获（仅本机为主控时立即启动；未授权时弹出权限引导并返回提示）。
    ///
    /// # Errors
    /// 权限不足、平台不支持或创建捕获钩子失败时返回 [`NodeError`]。
    pub fn enable_input_capture(self: &Arc<Self>) -> Result<(), NodeError> {
        let perm = sharescreen_input::check_input_permission();
        if !perm.is_empty() {
            sharescreen_input::prompt_input_permission();
            return Err(NodeError::InvalidArgument(perm));
        }
        self.input_wanted.store(true, Ordering::SeqCst);
        self.sync_input_role()?;
        self.on_change.notify_waiters();
        Ok(())
    }

    /// 停用本机键鼠捕获并立即恢复光标和焦点到本机。
    pub fn disable_input_capture(&self) {
        self.input_wanted.store(false, Ordering::SeqCst);
        self.stop_capture_internal();
        self.on_change.notify_waiters();
    }

    /// 主动弹出当前平台的输入权限引导。
    pub fn prompt_input_permission(&self) {
        sharescreen_input::prompt_input_permission();
    }

    /// 夺取输入主控权（热切换）：递增 `epoch` 广播全集群，按配置策略处理焦点并自动启用捕获。
    ///
    /// # Errors
    /// 权限不足或启用捕获失败时返回 [`NodeError`]。
    pub fn claim_controller(self: &Arc<Self>) -> Result<ClusterSnapshot, NodeError> {
        let policy = {
            self.config
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .focus_policy
        };
        let epoch = {
            let mut cluster = self
                .cluster
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            cluster.begin_local_claim(policy)
        };
        self.sessions
            .broadcast_control(&ControlMessage::ControllerClaim {
                new_controller_id: self.identity.device_id().to_owned(),
                epoch,
                policy,
            });
        // 夺取主控时尝试自动启用捕获（若缺少系统权限则留在未捕获状态并由 UI 引导授权）。
        let perm = sharescreen_input::check_input_permission();
        if perm.is_empty() {
            self.input_wanted.store(true, Ordering::SeqCst);
            let _ = self.sync_input_role();
        }
        self.on_change.notify_waiters();
        Ok(self.cluster_status())
    }

    /// 当前主控主动将控制权移交给指定在线设备。
    ///
    /// # Errors
    /// 本机非当前主控或目标设备不在线时返回 [`NodeError::InvalidArgument`]。
    pub fn handoff_controller(
        self: &Arc<Self>,
        target_id: &str,
    ) -> Result<ClusterSnapshot, NodeError> {
        let policy = {
            self.config
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .focus_policy
        };
        let epoch = {
            let mut cluster = self
                .cluster
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            cluster.begin_local_handoff(target_id, policy)
        }
        .ok_or_else(|| {
            NodeError::InvalidArgument("仅当前主控可将控制权移交给在线设备".to_owned())
        })?;

        self.stop_capture_preserving_focus(policy == FocusSwitchPolicy::KeepFocus);
        self.sessions
            .broadcast_control(&ControlMessage::ControllerHandoff {
                from_id: self.identity.device_id().to_owned(),
                to_id: target_id.to_owned(),
                epoch,
                policy,
            });
        self.on_change.notify_waiters();
        Ok(self.cluster_status())
    }

    /// 更新并持久化主控切换焦点策略（`KeepFocus` / `ReturnHome`）。
    ///
    /// # Errors
    /// 写入本地配置文件失败时返回 [`NodeError`]。
    pub fn set_focus_policy(
        &self,
        policy: FocusSwitchPolicy,
    ) -> Result<FocusSwitchPolicy, NodeError> {
        let snapshot = {
            let mut cfg = self
                .config
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            cfg.focus_policy = policy;
            cfg.clone()
        };
        save_json(&self.config_path, &snapshot)?;
        self.on_change.notify_waiters();
        Ok(policy)
    }

    /// 更新并持久化全局夺取主控热键。
    ///
    /// # Errors
    /// 热键为空或写入配置文件失败时返回 [`NodeError`]。
    pub fn set_claim_hotkey(&self, hotkey: &str) -> Result<String, NodeError> {
        let trimmed = hotkey.trim();
        if trimmed.is_empty() {
            return Err(NodeError::InvalidArgument("热键不能为空".to_owned()));
        }
        let snapshot = {
            let mut cfg = self
                .config
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            cfg.claim_hotkey = trimmed.to_owned();
            cfg.clone()
        };
        save_json(&self.config_path, &snapshot)?;
        self.on_change.notify_waiters();
        Ok(trimmed.to_owned())
    }

    /// 返回当前生效的文件落盘目录（未配置时默认系统下载目录）。
    #[must_use]
    pub fn effective_download_dir(&self) -> PathBuf {
        let configured = {
            self.config
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .download_dir
                .clone()
        };
        let trimmed = configured.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
        dirs::download_dir().unwrap_or_else(|| std::env::temp_dir().join("shareScreen-downloads"))
    }

    /// 返回当前同名文件冲突策略。
    #[must_use]
    pub fn conflict_policy(&self) -> ConflictPolicy {
        self.config
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .conflict_policy
    }

    /// 更新并持久化文件落盘目录。
    ///
    /// # Errors
    /// 写入本地配置文件失败时返回 [`NodeError`]。
    pub fn set_download_dir(&self, dir: &str) -> Result<String, NodeError> {
        let trimmed = dir.trim().to_owned();
        let snapshot = {
            let mut cfg = self
                .config
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            cfg.download_dir.clone_from(&trimmed);
            cfg.clone()
        };
        save_json(&self.config_path, &snapshot)?;
        self.on_change.notify_waiters();
        Ok(trimmed)
    }

    /// 更新并持久化同名文件冲突策略。
    ///
    /// # Errors
    /// 写入本地配置文件失败时返回 [`NodeError`]。
    pub fn set_conflict_policy(&self, policy: ConflictPolicy) -> Result<ConflictPolicy, NodeError> {
        let snapshot = {
            let mut cfg = self
                .config
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            cfg.conflict_policy = policy;
            cfg.clone()
        };
        save_json(&self.config_path, &snapshot)?;
        self.on_change.notify_waiters();
        Ok(policy)
    }

    /// 向已连接且已信任的设备发送本地文件（异步后台流式发送，不阻塞键鼠）。
    ///
    /// # Errors
    /// 文件列表为空或目标路径不存在时返回 [`NodeError::InvalidArgument`]。
    pub fn send_files_to_device(
        self: &Arc<Self>,
        device_id: &str,
        paths: Vec<String>,
    ) -> Result<usize, NodeError> {
        if paths.is_empty() {
            return Err(NodeError::InvalidArgument("请选择至少一个文件".to_owned()));
        }
        let mut valid_paths = Vec::with_capacity(paths.len());
        for raw in paths {
            let p = PathBuf::from(raw.trim());
            if !p.is_file() {
                return Err(NodeError::InvalidArgument(format!(
                    "仅支持发送存在的普通文件: {}",
                    p.display()
                )));
            }
            valid_paths.push(p);
        }
        let count = valid_paths.len();
        let policy = self.conflict_policy();
        let target_id = device_id.to_owned();
        let node = self.clone();

        self.runtime.spawn(async move {
            for file_path in valid_paths {
                let cb_node = node.clone();
                let cb: ProgressCallback = Box::new(move |prog| {
                    cb_node.record_transfer_progress(prog);
                });
                if let Err(err) = node
                    .sessions
                    .send_file(&target_id, &file_path, policy, &cb)
                    .await
                {
                    warn!(target = %target_id, file = %file_path.display(), error = %err, "发送跨机文件失败");
                }
            }
        });

        Ok(count)
    }

    /// 返回当前全部文件传输进度快照（按任务 ID 排序）。
    #[must_use]
    pub fn list_transfers(&self) -> Vec<TransferProgress> {
        let guard = self
            .transfers
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.values().cloned().collect()
    }

    /// 当前是否有正在进行中的文件传输（用于拖拽/传输保护判断）。
    #[must_use]
    pub fn has_active_transfer(&self) -> bool {
        let guard = self
            .transfers
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .values()
            .any(|t| matches!(t.status, TransferState::Pending | TransferState::InProgress))
    }

    /// 在系统文件管理器中显示已完成的传输文件。
    ///
    /// # Errors
    /// 找不到对应已完成文件时返回 [`NodeError::InvalidArgument`]。
    pub fn reveal_transfer_file(&self, transfer_id: &str) -> Result<(), NodeError> {
        let path = {
            let guard = self
                .transfers
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard
                .get(transfer_id)
                .filter(|t| !t.saved_path.is_empty())
                .map(|t| PathBuf::from(&t.saved_path))
        }
        .ok_or_else(|| NodeError::InvalidArgument("该传输任务尚无落盘文件".to_owned()))?;
        sharescreen_dnd::reveal_in_file_manager(&path);
        Ok(())
    }

    /// 导出脱敏后的运行诊断信息到指定 JSON 文件（不含私钥或有效配对码）。
    ///
    /// # Errors
    /// 写入目标文件失败时返回 [`NodeError`]。
    pub fn export_diagnostics(
        &self,
        dest_path: &Path,
        log_tail: Option<String>,
    ) -> Result<(), NodeError> {
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct DiagnosticsBundle {
            app: AppInfo,
            platform: PlatformStatus,
            displays: Vec<DisplayInfo>,
            cluster: ClusterSnapshot,
            devices: Vec<DeviceSummary>,
            layout: BTreeMap<String, BTreeMap<Side, String>>,
            transfers: Vec<TransferProgress>,
            log_tail: String,
        }

        let mut cluster = self.cluster_status();
        // 脱敏处理：不导出有效配对码。
        cluster.pairing_code.clear();

        let bundle = DiagnosticsBundle {
            app: self.app_info(),
            platform: self.platform_status(),
            displays: self.displays(),
            cluster,
            devices: self.list_devices(),
            layout: self.get_layout(),
            transfers: self.list_transfers(),
            log_tail: log_tail.unwrap_or_default(),
        };
        save_json(dest_path, &bundle)
    }

    fn record_transfer_progress(&self, progress: TransferProgress) {
        {
            let mut guard = self
                .transfers
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.insert(progress.transfer_id.clone(), progress);
        }
        self.on_change.notify_waiters();
    }

    /// 供托盘菜单展示的简要中文状态行（主控 / 焦点）。
    #[must_use]
    pub fn tray_status_label(&self) -> String {
        let snap = self.cluster_status();
        let ctrl = if snap.controller_id == snap.self_id {
            "本机".to_owned()
        } else {
            snap.controller_id.chars().take(8).collect()
        };
        let focus = if snap.focus_id == snap.self_id {
            "本机".to_owned()
        } else {
            snap.focus_id.chars().take(8).collect()
        };
        format!("主控: {ctrl} · 焦点: {focus}")
    }

    fn sync_input_role(self: &Arc<Self>) -> Result<(), NodeError> {
        let (is_ctrl, focus_id, policy) = {
            let guard = self
                .cluster
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let policy = self
                .config
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .focus_policy;
            (guard.is_controller(), guard.focus_id().to_owned(), policy)
        };
        if is_ctrl && self.input_wanted.load(Ordering::SeqCst) {
            {
                let mut fm = self
                    .focus
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                fm.sync_focus(&focus_id);
            }
            self.input
                .set_cursor_hidden(focus_id != self.identity.device_id());
            self.start_capture_internal()?;
        } else {
            self.stop_capture_preserving_focus(policy == FocusSwitchPolicy::KeepFocus);
        }
        Ok(())
    }

    fn start_capture_internal(self: &Arc<Self>) -> Result<(), NodeError> {
        if self.input_running.load(Ordering::SeqCst) {
            return Ok(());
        }
        self.sync_member_screens();
        let capture_node = self.clone();
        self.input.start_capture(Box::new(move |kind, cx, cy| {
            capture_node.on_local_input(kind, cx, cy)
        }))?;
        self.input_running.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn stop_capture_internal(&self) {
        self.stop_capture_preserving_focus(false);
    }

    fn stop_capture_preserving_focus(&self, keep_cluster_focus: bool) {
        if self.input_running.swap(false, Ordering::SeqCst) {
            self.input.stop_capture();
        }
        self.input.set_cursor_hidden(false);
        let epoch = {
            let guard = self
                .cluster
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.epoch()
        };
        let leftover = {
            let mut fm = self
                .focus
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            fm.return_home(epoch)
        };
        for (target, ev) in leftover {
            let _ = self
                .dispatch_tx
                .try_send(DispatchAction::SendInput(target, ev));
        }
        if !keep_cluster_focus {
            let self_id = self.identity.device_id().to_owned();
            let mut cluster = self
                .cluster
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            cluster.set_focus(self_id);
        }
    }

    fn on_local_input(&self, kind: InputKind, cursor_x: f64, cursor_y: f64) -> bool {
        let (is_ctrl, epoch) = {
            let guard = self
                .cluster
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (guard.is_controller(), guard.epoch())
        };
        if !is_ctrl {
            return false;
        }

        let decision = {
            let layout = self
                .layout
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut fm = self
                .focus
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            fm.handle_local(&layout, kind, cursor_x, cursor_y, epoch)
        };

        if let Some(next_focus) = decision.focus_changed {
            let is_local = next_focus == self.identity.device_id();
            self.input.set_cursor_hidden(!is_local);
            if let Some((hx, hy)) = decision.warp_home {
                self.input.warp_cursor(hx, hy);
            }
            let _ = self
                .dispatch_tx
                .try_send(DispatchAction::FocusChanged(next_focus));
        }

        for (target, ev) in decision.outbound {
            let _ = self
                .dispatch_tx
                .try_send(DispatchAction::SendInput(target, ev));
        }

        decision.suppress
    }

    fn handle_remote_input(&self, _from_id: &str, ev: &InputEvent) {
        let current_epoch = {
            let guard = self
                .cluster
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.epoch()
        };
        if ev.epoch != 0 && ev.epoch < current_epoch {
            return;
        }
        if matches!(ev.kind, InputKind::FocusEnter { .. }) {
            let self_id = self.identity.device_id().to_owned();
            {
                let mut cluster = self
                    .cluster
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                cluster.set_focus(self_id);
            }
            self.on_change.notify_waiters();
        }
        if let Err(err) = self.input.inject(&ev.kind) {
            debug!(error = %err, "注入远端输入失败");
        }
    }

    fn apply_remote_layout(&self, snapshot: LayoutSnapshot) {
        let updated = {
            let mut layout = self
                .layout
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            layout.apply_remote(snapshot)
        };
        if updated {
            let copy = self
                .layout
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            let _ = save_json(&self.layout_path, &copy);
            self.on_change.notify_waiters();
        }
    }

    fn sync_member_screens(&self) {
        let members = {
            let guard = self
                .cluster
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.members()
        };
        let mut fm = self
            .focus
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for m in members {
            let primary = m
                .displays
                .iter()
                .find(|d| d.primary)
                .or_else(|| m.displays.first());
            if let Some(d) = primary {
                fm.set_screen(
                    m.device_id,
                    ScreenSize {
                        width: f64::from(d.width),
                        height: f64::from(d.height),
                    },
                );
            }
        }
    }

    async fn run_dispatch_loop(self: Arc<Self>, mut rx: mpsc::Receiver<DispatchAction>) {
        loop {
            tokio::select! {
                () = self.shutdown.cancelled() => break,
                action = rx.recv() => {
                    let Some(action) = action else { break };
                    match action {
                        DispatchAction::SendInput(target, ev) => {
                            let _ = self.sessions.send_input(&target, ev);
                        }
                        DispatchAction::FocusChanged(next_focus) => {
                            {
                                let mut cluster = self
                                    .cluster
                                    .write()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                                cluster.set_focus(next_focus);
                            }
                            self.on_change.notify_waiters();
                        }
                    }
                }
            }
        }
    }

    async fn background_loop(self: Arc<Self>) {
        let mut ticker = tokio::time::interval(Duration::from_secs(5));
        ticker.tick().await;
        loop {
            tokio::select! {
                () = self.shutdown.cancelled() => break,
                _ = self.on_change.notified() => {
                    self.sync_member_screens();
                    let _ = self.sync_input_role();
                }
                _ = ticker.tick() => {
                    self.try_auto_connect().await;
                }
            }
        }
    }

    async fn try_auto_connect(&self) {
        let mut connected: HashSet<String> = self.sessions.connected_ids().into_iter().collect();
        for peer in self.discovery.peers() {
            if connected.contains(&peer.device_id) || !self.identity.is_trusted(&peer.fingerprint) {
                continue;
            }
            if self
                .sessions
                .connect(&peer.host, peer.port, None)
                .await
                .is_ok()
            {
                connected.insert(peer.device_id.clone());
                self.after_connect_sync();
            }
        }
        for trusted in self.identity.trusted_list() {
            if connected.contains(&trusted.device_id) {
                continue;
            }
            let (Some(host), Some(port)) = (trusted.last_host, trusted.last_port) else {
                continue;
            };
            if self.sessions.connect(&host, port, None).await.is_ok() {
                connected.insert(trusted.device_id);
                self.after_connect_sync();
            }
        }
    }
}

fn detect_device_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "本机设备".to_owned())
}

fn load_json_best_effort<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let raw = fs::read_to_string(path).ok()?;
    match serde_json::from_str::<T>(&raw) {
        Ok(val) => Some(val),
        Err(err) => {
            warn!(path = %path.display(), error = %err, "JSON 文件解析失败，已回落默认值");
            None
        }
    }
}

fn save_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<(), NodeError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let body = serde_json::to_string_pretty(value)?;
    fs::write(path, body)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn node_persists_locale_layout_and_pairing() {
        let dir =
            std::env::temp_dir().join(format!("sharescreen-node-r2-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        let node = Node::start_with_port(Some(dir.clone()), 0).expect("start node");
        assert!(node.cluster_status().port > 0);
        assert!(!node.displays().is_empty());
        assert_eq!(node.locale(), "zh-CN");
        assert_eq!(node.set_locale("en").expect("save locale"), "en");

        let paired = node.begin_pairing();
        assert!(paired.pairing_active);
        assert_eq!(paired.pairing_code.len(), 6);
        assert!(!node.cancel_pairing().pairing_active);

        node.set_layout_neighbor("peer-win", Side::Right)
            .expect("save layout neighbor");
        assert!(!node.get_layout().is_empty());

        node.stop();
        let reloaded = Node::start_with_port(Some(dir.clone()), 0).expect("reload node");
        assert_eq!(reloaded.locale(), "en");
        reloaded
            .set_focus_policy(FocusSwitchPolicy::ReturnHome)
            .expect("save policy");
        reloaded
            .set_claim_hotkey("CommandOrControl+Alt+S")
            .expect("save hotkey");
        let snap = reloaded.claim_controller().expect("claim controller");
        assert_eq!(snap.epoch, 2);
        assert_eq!(snap.focus_policy, FocusSwitchPolicy::ReturnHome);
        assert_eq!(snap.claim_hotkey, "CommandOrControl+Alt+S");

        reloaded.clear_layout();
        assert!(reloaded.get_layout().is_empty());

        let diag_path = dir.join("diag.json");
        reloaded
            .export_diagnostics(&diag_path, Some("test log line".to_owned()))
            .expect("export diagnostics");
        let diag_raw = fs::read_to_string(&diag_path).expect("read diag");
        assert!(diag_raw.contains("test log line"));

        reloaded.stop();

        let _ = fs::remove_dir_all(&dir);
    }
}
