//! QUIC + mTLS 会话管理器：监听、拨号、6 位配对码认证、集群同步与 3 次心跳判离线。

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use quinn::{Connection, Endpoint, RecvStream, SendStream};
use rand::Rng;
use rustls::pki_types::CertificateDer;
use sharescreen_core::ClusterState;
use sharescreen_proto::frame::{FRAME_HEADER_LEN, decode_header, decode_payload, encode_frame};
use sharescreen_proto::input::InputEvent;
use sharescreen_proto::remote::{MAX_REMOTE_FRAME_BYTES, RemoteFrame, decode_remote_frame};
use sharescreen_proto::transfer::{ConflictPolicy, TransferProgress};
use sharescreen_proto::{
    ControlMessage, DEFAULT_PORT, DisplayInfo, LayoutSnapshot, MemberInfo, PROTOCOL_MAJOR_VERSION,
    StreamKind,
};
use sharescreen_transfer::{ProgressCallback, send_file_over_stream};
use tokio::sync::{Notify, mpsc};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

use crate::NetError;
use crate::identity::{IdentityStore, TrustedPeer, fingerprint_der};

/// 控制面单连接发送队列上限（有界队列，防慢对端拖垮内存）。
const CONTROL_QUEUE_CAPACITY: usize = 64;

/// 输入流单连接发送队列上限（高频鼠标移动有界缓冲，满时报错不阻塞捕获线程）。
const INPUT_QUEUE_CAPACITY: usize = 256;

/// 远端输入事件接收回调类型。
pub type InputHandler = Arc<dyn Fn(String, InputEvent) + Send + Sync>;

/// 远端布局同步接收回调类型。
pub type LayoutSyncHandler = Arc<dyn Fn(LayoutSnapshot) + Send + Sync>;

/// 入站文件传输流接收回调类型。
pub type FileStreamHandler = Arc<dyn Fn(String, SendStream, RecvStream) + Send + Sync>;

/// 远程桌面与剪贴板控制消息回调类型。
pub type RemoteControlHandler = Arc<dyn Fn(String, ControlMessage) + Send + Sync>;

/// 远程桌面视频帧接收回调类型。
pub type RemoteFrameHandler = Arc<dyn Fn(String, RemoteFrame) + Send + Sync>;

/// 配对码默认有效期（秒）。
const PAIRING_TTL_SECS: u64 = 60;

/// 连续未收到心跳响应达到该次数后判定对端离线。
pub const HEARTBEAT_MAX_MISSES: u8 = 3;

/// 默认心跳周期（2 秒，3 次未响应即 6 秒判离线）。
pub const DEFAULT_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(2);

/// 控制面读/写帧辅助：写入带 8 字节帧头的 `ControlMessage`。
async fn write_control_frame(send: &mut SendStream, msg: &ControlMessage) -> Result<(), NetError> {
    let bytes = encode_frame(msg)?;
    send.write_all(&bytes)
        .await
        .map_err(|e| NetError::Quic(format!("写入控制帧失败: {e}")))?;
    Ok(())
}

/// 控制面读/写帧辅助：读取并解码一帧 `ControlMessage`。
async fn read_control_frame(recv: &mut RecvStream) -> Result<ControlMessage, NetError> {
    let mut header = [0u8; FRAME_HEADER_LEN];
    recv.read_exact(&mut header)
        .await
        .map_err(|e| NetError::Quic(format!("读取控制帧头失败: {e}")))?;
    let body_len = decode_header(header)?;
    let mut body = vec![0u8; body_len];
    recv.read_exact(&mut body)
        .await
        .map_err(|e| NetError::Quic(format!("读取控制帧体失败: {e}")))?;
    Ok(decode_payload(&body)?)
}

#[derive(Debug, Clone)]
struct PairingWindow {
    code: String,
    expires_at: SystemTime,
}

struct ActivePeer {
    conn: Connection,
    control_tx: mpsc::Sender<ControlMessage>,
    input_tx: mpsc::Sender<InputEvent>,
    trusted_fp: String,
}

/// QUIC 会话管理器。
pub struct SessionManager {
    endpoint: Endpoint,
    port: u16,
    identity: Arc<IdentityStore>,
    cluster: Arc<RwLock<ClusterState>>,
    displays: Vec<DisplayInfo>,
    sessions: Arc<RwLock<HashMap<String, ActivePeer>>>,
    pairing: Arc<RwLock<Option<PairingWindow>>>,
    heartbeat_interval: Duration,
    on_change: Arc<Notify>,
    on_input: RwLock<Option<InputHandler>>,
    on_layout: RwLock<Option<LayoutSyncHandler>>,
    on_file: RwLock<Option<FileStreamHandler>>,
    on_remote_control: RwLock<Option<RemoteControlHandler>>,
    on_remote_frame: RwLock<Option<RemoteFrameHandler>>,
    shutdown: CancellationToken,
}

impl SessionManager {
    /// 启动 QUIC 监听；`preferred_port == 0` 时由系统分配随机端口（适合单测）。
    ///
    /// # Errors
    /// TLS 配置构造或 UDP 端口绑定失败时返回 [`NetError`]。
    pub fn start(
        preferred_port: u16,
        identity: Arc<IdentityStore>,
        cluster: Arc<RwLock<ClusterState>>,
        displays: Vec<DisplayInfo>,
        on_change: Arc<Notify>,
    ) -> Result<Arc<Self>, NetError> {
        Self::start_with_heartbeat(
            preferred_port,
            DEFAULT_HEARTBEAT_INTERVAL,
            identity,
            cluster,
            displays,
            on_change,
        )
    }

    /// 启动 QUIC 监听并允许自定义心跳间隔（供单元测试加速验证 3 次超时离线）。
    ///
    /// # Errors
    /// TLS 配置构造或 UDP 端口绑定失败时返回 [`NetError`]。
    pub fn start_with_heartbeat(
        preferred_port: u16,
        heartbeat_interval: Duration,
        identity: Arc<IdentityStore>,
        cluster: Arc<RwLock<ClusterState>>,
        displays: Vec<DisplayInfo>,
        on_change: Arc<Notify>,
    ) -> Result<Arc<Self>, NetError> {
        let server_cfg = identity.quic_server_config()?;
        let client_cfg = identity.quic_client_config()?;

        let (mut endpoint, bound_port) = bind_endpoint(preferred_port, server_cfg)?;
        endpoint.set_default_client_config(client_cfg);

        let manager = Arc::new(Self {
            endpoint,
            port: bound_port,
            identity,
            cluster,
            displays: if displays.is_empty() {
                vec![DisplayInfo::default_primary()]
            } else {
                displays
            },
            sessions: Arc::new(RwLock::new(HashMap::new())),
            pairing: Arc::new(RwLock::new(None)),
            heartbeat_interval,
            on_change,
            on_input: RwLock::new(None),
            on_layout: RwLock::new(None),
            on_file: RwLock::new(None),
            on_remote_control: RwLock::new(None),
            on_remote_frame: RwLock::new(None),
            shutdown: CancellationToken::new(),
        });

        let accept_mgr = manager.clone();
        tokio::spawn(async move {
            accept_mgr.accept_loop().await;
        });

        info!(port = bound_port, "QUIC 会话监听已启动");
        Ok(manager)
    }

    /// 注册远端输入事件接收回调（由 `Node` 挂载，收到后校验 epoch 并注入本机）。
    pub fn set_input_handler(&self, handler: InputHandler) {
        let mut guard = self
            .on_input
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = Some(handler);
    }

    /// 注册远端布局同步接收回调（由 `Node` 挂载）。
    pub fn set_layout_handler(&self, handler: LayoutSyncHandler) {
        let mut guard = self
            .on_layout
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = Some(handler);
    }

    /// 注册入站文件流接收回调（由 `Node` 挂载，在独立流上落盘）。
    pub fn set_file_handler(&self, handler: FileStreamHandler) {
        let mut guard = self
            .on_file
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = Some(handler);
    }

    /// 注册远程桌面与剪贴板控制消息回调。
    pub fn set_remote_control_handler(&self, handler: RemoteControlHandler) {
        let mut guard = self
            .on_remote_control
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = Some(handler);
    }

    /// 注册远程桌面视频帧接收回调。
    pub fn set_remote_frame_handler(&self, handler: RemoteFrameHandler) {
        let mut guard = self
            .on_remote_frame
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = Some(handler);
    }

    /// 向指定在线对端发送控制消息（用于远程桌面启停与输入回传）。
    ///
    /// # Errors
    /// 对端未连接或控制队列已满时返回 [`NetError`]。
    pub fn send_control_to(&self, device_id: &str, msg: ControlMessage) -> Result<(), NetError> {
        let tx = {
            let guard = self
                .sessions
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard
                .get(device_id)
                .map(|p| p.control_tx.clone())
                .ok_or_else(|| NetError::Protocol(format!("设备「{device_id}」未连接")))?
        };
        tx.try_send(msg)
            .map_err(|_| NetError::Protocol("控制消息发送队列已满".to_owned()))
    }

    /// 向所有已连接可信设备广播剪贴板文本同步。
    pub fn broadcast_clipboard(&self, seq: u64, text: &str) {
        let txs: Vec<mpsc::Sender<ControlMessage>> = {
            let guard = self
                .sessions
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard
                .values()
                .filter(|p| self.identity.is_trusted(&p.trusted_fp))
                .map(|p| p.control_tx.clone())
                .collect()
        };
        for tx in txs {
            let _ = tx.try_send(ControlMessage::ClipboardSync {
                seq,
                text: text.to_owned(),
            });
        }
    }

    /// 查询指定在线对端当前的 QUIC 链路 RTT（毫秒）。
    #[must_use]
    pub fn peer_rtt_ms(&self, device_id: &str) -> Option<u32> {
        let guard = self
            .sessions
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .get(device_id)
            .map(|p| u32::try_from(p.conn.rtt().as_millis()).unwrap_or(u32::MAX))
    }

    /// 打开一条发往对端的 `StreamKind::RemoteDesktop` 单向视频流。
    ///
    /// # Errors
    /// 对端未连接、未信任或打开 QUIC 流失败时返回 [`NetError`]。
    pub async fn open_remote_stream(&self, device_id: &str) -> Result<SendStream, NetError> {
        let conn = {
            let guard = self
                .sessions
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let peer = guard
                .get(device_id)
                .ok_or_else(|| NetError::Protocol(format!("设备「{device_id}」未连接")))?;
            if !self.identity.is_trusted(&peer.trusted_fp) {
                return Err(NetError::Protocol("对端尚未完成配对信任".to_owned()));
            }
            peer.conn.clone()
        };
        let mut send = conn
            .open_uni()
            .await
            .map_err(|e| NetError::Quic(format!("打开远程桌面视频流失败: {e}")))?;
        send.write_all(&[StreamKind::RemoteDesktop.to_byte()])
            .await
            .map_err(|e| NetError::Quic(format!("写入远程桌面流类型失败: {e}")))?;
        Ok(send)
    }

    /// 在独立 QUIC `StreamKind::File` 双向流上向已信任设备发送单个文件（不阻塞键鼠通道）。
    ///
    /// # Errors
    /// 设备未连接、未信任、打开流失败或传输校验失败时返回 [`NetError`]。
    pub async fn send_file(
        &self,
        device_id: &str,
        file_path: &Path,
        policy: ConflictPolicy,
        on_progress: &ProgressCallback,
    ) -> Result<TransferProgress, NetError> {
        let conn = {
            let guard = self
                .sessions
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let peer = guard
                .get(device_id)
                .ok_or_else(|| NetError::Protocol("目标设备未连接".to_owned()))?;
            if !self.identity.is_trusted(&peer.trusted_fp) {
                return Err(NetError::Protocol("拒绝向未信任设备传输文件".to_owned()));
            }
            peer.conn.clone()
        };

        let (mut send, mut recv) = conn
            .open_bi()
            .await
            .map_err(|e| NetError::Quic(format!("打开文件传输流失败: {e}")))?;
        send.write_all(&[StreamKind::File.to_byte()])
            .await
            .map_err(|e| NetError::Quic(format!("写入文件流类型失败: {e}")))?;

        send_file_over_stream(
            &mut send,
            &mut recv,
            device_id,
            file_path,
            policy,
            on_progress,
        )
        .await
        .map_err(|e| NetError::Protocol(e.to_string()))
    }

    /// 向指定已信任对端发送一条逻辑输入事件（经专用 QUIC 单向流异步发送，不阻塞调用方）。
    ///
    /// # Errors
    /// 对端未连接、未信任或输入发送队列已满时返回 [`NetError`]。
    pub fn send_input(&self, device_id: &str, event: InputEvent) -> Result<(), NetError> {
        let tx = {
            let guard = self
                .sessions
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let peer = guard
                .get(device_id)
                .ok_or_else(|| NetError::Protocol("目标设备未连接".to_owned()))?;
            if !self.identity.is_trusted(&peer.trusted_fp) {
                return Err(NetError::Protocol("拒绝向未信任设备发送输入".to_owned()));
            }
            peer.input_tx.clone()
        };
        tx.try_send(event)
            .map_err(|_| NetError::Quic("输入发送队列已满".to_owned()))
    }

    /// 向所有已连接且已信任的对端广播任意控制面消息。
    pub fn broadcast_control(&self, msg: &ControlMessage) {
        let txs: Vec<mpsc::Sender<ControlMessage>> = {
            let guard = self
                .sessions
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard
                .values()
                .filter(|p| self.identity.is_trusted(&p.trusted_fp))
                .map(|p| p.control_tx.clone())
                .collect()
        };
        for tx in txs {
            let _ = tx.try_send(msg.clone());
        }
    }

    /// 向所有已连接且已信任的对端广播当前布局快照。
    pub fn broadcast_layout(&self, layout: &LayoutSnapshot) {
        self.broadcast_control(&ControlMessage::LayoutSync(layout.clone()));
    }

    /// 实际绑定的监听端口。
    #[must_use]
    pub const fn port(&self) -> u16 {
        self.port
    }

    /// 生成 6 位随机配对码，有效期 60 秒。
    #[must_use]
    pub fn begin_pairing(&self) -> (String, i64) {
        let code: String = {
            let mut rng = rand::thread_rng();
            (0..6)
                .map(|_| char::from(b'0' + rng.gen_range(0..10)))
                .collect()
        };
        let expires_at = SystemTime::now() + Duration::from_secs(PAIRING_TTL_SECS);
        let exp_unix = to_unix_secs(expires_at);
        {
            let mut guard = self
                .pairing
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *guard = Some(PairingWindow {
                code: code.clone(),
                expires_at,
            });
        }
        self.on_change.notify_waiters();
        (code, exp_unix)
    }

    /// 立即关闭当前配对窗口。
    pub fn cancel_pairing(&self) {
        {
            let mut guard = self
                .pairing
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *guard = None;
        }
        self.on_change.notify_waiters();
    }

    /// 查询当前配对窗口状态：`(code, expiry_unix_secs, active)`。
    #[must_use]
    pub fn pairing_status(&self) -> (String, i64, bool) {
        let guard = self
            .pairing
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match guard.as_ref() {
            Some(win) if SystemTime::now() < win.expires_at => {
                (win.code.clone(), to_unix_secs(win.expires_at), true)
            }
            _ => (String::new(), 0, false),
        }
    }

    /// 返回当前已建立活跃会话的对端设备 ID 列表。
    #[must_use]
    pub fn connected_ids(&self) -> Vec<String> {
        let guard = self
            .sessions
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.keys().cloned().collect()
    }

    /// 主动拨号连接对端；若 `pair_code` 为 `Some` 则发起配对认证，否则校验对端是否已在信任列表。
    ///
    /// # Errors
    /// 拨号超时、握手失败、指纹不一致、配对码错误或设备未信任时返回 [`NetError`]。
    pub async fn connect(
        self: &Arc<Self>,
        host: &str,
        port: u16,
        pair_code: Option<&str>,
    ) -> Result<String, NetError> {
        let trimmed_host = host.trim();
        let addr = if let Ok(ip) = trimmed_host.parse::<IpAddr>() {
            SocketAddr::new(ip, port)
        } else {
            let mut resolved: Vec<SocketAddr> = tokio::net::lookup_host((trimmed_host, port))
                .await
                .map_err(|_| NetError::Protocol(format!("无法解析对端地址: {trimmed_host}")))?
                .collect();
            // 优先使用 IPv4（兼容 Tailscale 100.x.y.z 与局域网），无 IPv4 时回退到首个可用地址。
            resolved.sort_by_key(|a| u8::from(!a.is_ipv4()));
            resolved
                .into_iter()
                .next()
                .ok_or_else(|| NetError::Protocol(format!("无法解析对端地址: {trimmed_host}")))?
        };

        let connecting = self
            .endpoint
            .connect(addr, "sharescreen.local")
            .map_err(|e| NetError::Quic(format!("发起 QUIC 连接失败: {e}")))?;
        let conn = timeout(Duration::from_secs(8), connecting)
            .await
            .map_err(|_| NetError::Quic("连接超时".to_owned()))?
            .map_err(|e| NetError::Quic(format!("QUIC 握手失败: {e}")))?;

        let (mut send, mut recv) = conn
            .open_bi()
            .await
            .map_err(|e| NetError::Quic(format!("打开控制流失败: {e}")))?;
        send.write_all(&[StreamKind::Control.to_byte()])
            .await
            .map_err(|e| NetError::Quic(format!("写入流类型失败: {e}")))?;

        let peer = self.handshake(&conn, &mut send, &mut recv).await?;

        if let Some(code) = pair_code {
            self.perform_client_pairing(&peer, code, &mut send, &mut recv)
                .await?;
        } else if !self.identity.is_trusted(&peer.fingerprint) {
            conn.close(1u32.into(), b"untrusted");
            return Err(NetError::Protocol(
                "尚未信任该设备，请先完成配对".to_owned(),
            ));
        }

        let _ = self
            .identity
            .update_endpoint(&peer.fingerprint, trimmed_host, port);
        let device_id = peer.device_id.clone();
        self.register_and_spawn(peer, conn, send, recv, true);
        Ok(device_id)
    }

    /// 停止监听并优雅关闭全部已建立会话。
    pub fn stop(&self) {
        self.shutdown.cancel();
        let conns: Vec<Connection> = {
            let mut guard = self
                .sessions
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.drain().map(|(_, p)| p.conn).collect()
        };
        for conn in conns {
            conn.close(0u32.into(), b"shutdown");
        }
        self.endpoint.close(0u32.into(), b"shutdown");
    }

    async fn accept_loop(self: Arc<Self>) {
        loop {
            tokio::select! {
                () = self.shutdown.cancelled() => break,
                incoming = self.endpoint.accept() => {
                    let Some(incoming) = incoming else { break };
                    let mgr = self.clone();
                    tokio::spawn(async move {
                        if let Err(err) = mgr.handle_incoming(incoming).await {
                            debug!(error = %err, "入站 QUIC 会话结束");
                        }
                    });
                }
            }
        }
    }

    async fn handle_incoming(self: &Arc<Self>, incoming: quinn::Incoming) -> Result<(), NetError> {
        let conn = timeout(Duration::from_secs(10), incoming)
            .await
            .map_err(|_| NetError::Quic("入站握手超时".to_owned()))?
            .map_err(|e| NetError::Quic(format!("入站 QUIC 握手失败: {e}")))?;

        let (mut send, mut recv) = timeout(Duration::from_secs(10), conn.accept_bi())
            .await
            .map_err(|_| NetError::Quic("等待控制流超时".to_owned()))?
            .map_err(|e| NetError::Quic(format!("接收控制流失败: {e}")))?;

        let mut kind = [0u8; 1];
        recv.read_exact(&mut kind)
            .await
            .map_err(|e| NetError::Quic(format!("读取流类型失败: {e}")))?;
        if StreamKind::from_byte(kind[0]) != Some(StreamKind::Control) {
            conn.close(2u32.into(), b"expected control stream");
            return Err(NetError::Protocol(format!(
                "期望控制流，收到流类型 {}",
                kind[0]
            )));
        }

        let peer = self.handshake(&conn, &mut send, &mut recv).await?;
        let trusted = self.identity.is_trusted(&peer.fingerprint);
        self.register_and_spawn(peer, conn, send, recv, trusted);
        Ok(())
    }

    async fn handshake(
        &self,
        conn: &Connection,
        send: &mut SendStream,
        recv: &mut RecvStream,
    ) -> Result<MemberInfo, NetError> {
        let local_hello = ControlMessage::Hello {
            device_id: self.identity.device_id().to_owned(),
            name: self.identity.name().to_owned(),
            os: std::env::consts::OS.to_owned(),
            protocol_version: PROTOCOL_MAJOR_VERSION,
            fingerprint: self.identity.fingerprint().to_owned(),
            port: self.port,
            displays: self.displays.clone(),
        };
        write_control_frame(send, &local_hello).await?;

        let remote_msg = timeout(Duration::from_secs(10), read_control_frame(recv))
            .await
            .map_err(|_| NetError::Protocol("等待对端 Hello 超时".to_owned()))??;

        let ControlMessage::Hello {
            device_id,
            name,
            os,
            protocol_version,
            fingerprint,
            displays,
            ..
        } = remote_msg
        else {
            return Err(NetError::Protocol("期望收到 Hello 首包".to_owned()));
        };

        if protocol_version != PROTOCOL_MAJOR_VERSION {
            return Err(NetError::Protocol(format!(
                "协议版本不兼容: 期望 {PROTOCOL_MAJOR_VERSION}，对端为 {protocol_version}"
            )));
        }

        let tls_fp = extract_peer_fingerprint(conn)?;
        if !fingerprint.is_empty() && fingerprint != tls_fp {
            return Err(NetError::Protocol(
                "对端声明指纹与 TLS 证书不一致".to_owned(),
            ));
        }

        Ok(MemberInfo {
            device_id,
            name,
            os,
            online: true,
            fingerprint: tls_fp,
            displays,
        })
    }

    async fn perform_client_pairing(
        &self,
        peer: &MemberInfo,
        code: &str,
        send: &mut SendStream,
        recv: &mut RecvStream,
    ) -> Result<(), NetError> {
        let req = ControlMessage::PairRequest {
            code: code.to_owned(),
            device_id: self.identity.device_id().to_owned(),
            name: self.identity.name().to_owned(),
            fingerprint: self.identity.fingerprint().to_owned(),
        };
        write_control_frame(send, &req).await?;

        let resp = timeout(Duration::from_secs(15), read_control_frame(recv))
            .await
            .map_err(|_| NetError::Protocol("等待配对响应超时".to_owned()))??;

        match resp {
            ControlMessage::PairResponse { ok: true, .. } => {
                self.identity.trust(TrustedPeer {
                    device_id: peer.device_id.clone(),
                    name: peer.name.clone(),
                    fingerprint: peer.fingerprint.clone(),
                    last_host: None,
                    last_port: None,
                })?;
                Ok(())
            }
            ControlMessage::PairResponse { ok: false, message } => {
                Err(NetError::Protocol(format!("配对失败: {message}")))
            }
            _ => Err(NetError::Protocol("收到意外的配对响应帧".to_owned())),
        }
    }

    fn register_and_spawn(
        self: &Arc<Self>,
        peer: MemberInfo,
        conn: Connection,
        send: SendStream,
        recv: RecvStream,
        send_initial_sync: bool,
    ) {
        let device_id = peer.device_id.clone();
        let peer_fp = peer.fingerprint.clone();
        let peer_name = peer.name.clone();

        let (control_tx, control_rx) = mpsc::channel(CONTROL_QUEUE_CAPACITY);
        let (input_tx, input_rx) = mpsc::channel(INPUT_QUEUE_CAPACITY);

        {
            let mut sessions = self
                .sessions
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(old) = sessions.insert(
                device_id.clone(),
                ActivePeer {
                    conn: conn.clone(),
                    control_tx: control_tx.clone(),
                    input_tx,
                    trusted_fp: peer_fp.clone(),
                },
            ) {
                old.conn.close(0u32.into(), b"replaced");
            }
        }

        {
            let mut cluster = self
                .cluster
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            cluster.upsert_member(peer);
        }
        self.on_change.notify_waiters();

        if send_initial_sync {
            let sync = {
                let cluster = self
                    .cluster
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                cluster.sync_payload()
            };
            let _ = control_tx.try_send(ControlMessage::ClusterSync(sync));
        }

        // 出站输入单向流发送协程（仅在有输入事件时按需建立单向流）。
        let out_input_conn = conn.clone();
        let out_input_shutdown = self.shutdown.clone();
        tokio::spawn(async move {
            run_outbound_input_stream(out_input_conn, input_rx, out_input_shutdown).await;
        });

        // 额外流接收协程（承载入站 Input 流，以及 R5 的 File 流）。
        let extra_mgr = self.clone();
        let extra_conn = conn.clone();
        let extra_id = device_id.clone();
        let extra_fp = peer_fp.clone();
        tokio::spawn(async move {
            extra_mgr
                .accept_extra_streams(extra_id, extra_fp, extra_conn)
                .await;
        });

        // 控制流主循环（含心跳与 3 次未响应判离线）。
        let mgr = self.clone();
        tokio::spawn(async move {
            mgr.serve_control(
                device_id, peer_name, peer_fp, conn, send, recv, control_tx, control_rx,
            )
            .await;
        });
    }

    #[allow(clippy::too_many_arguments)]
    async fn serve_control(
        self: Arc<Self>,
        device_id: String,
        peer_name: String,
        peer_fp: String,
        conn: Connection,
        mut send: SendStream,
        mut recv: RecvStream,
        control_tx: mpsc::Sender<ControlMessage>,
        mut control_rx: mpsc::Receiver<ControlMessage>,
    ) {
        let mut hb_ticker = tokio::time::interval(self.heartbeat_interval);
        hb_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // 消耗首个立即触发的 tick，等待一个完整间隔后再发首次心跳。
        hb_ticker.tick().await;

        let mut missed_heartbeats: u8 = 0;

        loop {
            tokio::select! {
                () = self.shutdown.cancelled() => break,
                outbound = control_rx.recv() => {
                    let Some(msg) = outbound else { break };
                    if write_control_frame(&mut send, &msg).await.is_err() {
                        break;
                    }
                }
                _ = hb_ticker.tick() => {
                    if !self.identity.is_trusted(&peer_fp) {
                        // 未完成配对的连接不发心跳，等待 PairRequest 或对端关闭。
                        continue;
                    }
                    if missed_heartbeats >= HEARTBEAT_MAX_MISSES {
                        warn!(device_id = %device_id, misses = missed_heartbeats, "心跳连续超时，判定对端离线");
                        break;
                    }
                    missed_heartbeats = missed_heartbeats.saturating_add(1);
                    let hb = ControlMessage::Heartbeat { ts_unix_secs: now_unix_secs() };
                    if write_control_frame(&mut send, &hb).await.is_err() {
                        break;
                    }
                }
                inbound = read_control_frame(&mut recv) => {
                    let Ok(msg) = inbound else { break };
                    missed_heartbeats = 0;
                    if self.handle_control_message(&device_id, &peer_name, &peer_fp, msg, &control_tx).is_err() {
                        break;
                    }
                }
            }
        }

        conn.close(0u32.into(), b"closed");
        self.remove_session(&device_id);
        {
            let mut cluster = self
                .cluster
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            cluster.set_online(&device_id, false);
        }
        self.on_change.notify_waiters();
    }

    fn handle_control_message(
        &self,
        device_id: &str,
        peer_name: &str,
        peer_fp: &str,
        msg: ControlMessage,
        control_tx: &mpsc::Sender<ControlMessage>,
    ) -> Result<(), NetError> {
        match msg {
            ControlMessage::PairRequest { code, .. } => {
                let (ok, message) = self.evaluate_pair_code(&code, peer_fp);
                let _ = control_tx.try_send(ControlMessage::PairResponse {
                    ok,
                    message: message.to_owned(),
                });
                if ok {
                    self.identity.trust(TrustedPeer {
                        device_id: device_id.to_owned(),
                        name: peer_name.to_owned(),
                        fingerprint: peer_fp.to_owned(),
                        last_host: None,
                        last_port: None,
                    })?;
                    let sync = {
                        let cluster = self
                            .cluster
                            .read()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        cluster.sync_payload()
                    };
                    let _ = control_tx.try_send(ControlMessage::ClusterSync(sync));
                    self.on_change.notify_waiters();
                }
            }
            ControlMessage::ClusterSync(sync) => {
                if !self.identity.is_trusted(peer_fp) {
                    return Err(NetError::Protocol("拒绝未信任设备的集群同步".to_owned()));
                }
                {
                    let mut cluster = self
                        .cluster
                        .write()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    cluster.apply_remote(sync);
                }
                self.on_change.notify_waiters();
            }
            ControlMessage::LayoutSync(layout) => {
                if !self.identity.is_trusted(peer_fp) {
                    return Err(NetError::Protocol("拒绝未信任设备的布局同步".to_owned()));
                }
                let handler = self
                    .on_layout
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone();
                if let Some(cb) = handler {
                    cb(layout);
                }
            }
            ControlMessage::ControllerClaim {
                new_controller_id,
                epoch,
                policy,
            } => {
                if !self.identity.is_trusted(peer_fp) {
                    return Err(NetError::Protocol("拒绝未信任设备的主控声明".to_owned()));
                }
                let changed = {
                    let mut cluster = self
                        .cluster
                        .write()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    cluster.apply_controller_switch(&new_controller_id, epoch, policy)
                };
                if changed {
                    self.on_change.notify_waiters();
                }
            }
            ControlMessage::ControllerHandoff {
                to_id,
                epoch,
                policy,
                ..
            } => {
                if !self.identity.is_trusted(peer_fp) {
                    return Err(NetError::Protocol("拒绝未信任设备的主控移交".to_owned()));
                }
                let changed = {
                    let mut cluster = self
                        .cluster
                        .write()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    cluster.apply_controller_switch(&to_id, epoch, policy)
                };
                if changed {
                    self.on_change.notify_waiters();
                }
            }
            ControlMessage::Heartbeat { .. } => {
                let _ = control_tx.try_send(ControlMessage::HeartbeatAck {
                    ts_unix_secs: now_unix_secs(),
                });
            }
            ControlMessage::RemoteStart { .. }
            | ControlMessage::RemoteAdjust { .. }
            | ControlMessage::RemoteStop
            | ControlMessage::RemoteInput(_)
            | ControlMessage::ClipboardSync { .. } => {
                if !self.identity.is_trusted(peer_fp) {
                    return Err(NetError::Protocol(
                        "拒绝未信任设备的远程桌面/剪贴板消息".to_owned(),
                    ));
                }
                let handler = self
                    .on_remote_control
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone();
                if let Some(cb) = handler {
                    cb(device_id.to_owned(), msg);
                }
            }
            ControlMessage::HeartbeatAck { .. }
            | ControlMessage::Hello { .. }
            | ControlMessage::PairResponse { .. }
            | ControlMessage::DragBegin { .. }
            | ControlMessage::DragCancel { .. } => {}
        }
        Ok(())
    }

    fn evaluate_pair_code(&self, code: &str, peer_fp: &str) -> (bool, &'static str) {
        if peer_fp.is_empty() {
            return (false, "无效证书");
        }
        let guard = self
            .pairing
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(win) = guard.as_ref() else {
            return (false, "当前未开放配对或已过期");
        };
        if SystemTime::now() >= win.expires_at {
            return (false, "当前未开放配对或已过期");
        }
        if win.code != code {
            return (false, "配对码错误");
        }
        (true, "配对成功")
    }

    fn remove_session(&self, device_id: &str) {
        let mut sessions = self
            .sessions
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        sessions.remove(device_id);
    }
}

impl SessionManager {
    async fn accept_extra_streams(
        self: Arc<Self>,
        device_id: String,
        peer_fp: String,
        conn: Connection,
    ) {
        loop {
            tokio::select! {
                () = self.shutdown.cancelled() => break,
                bi = conn.accept_bi() => {
                    let Ok((send, mut recv)) = bi else { break };
                    let mut kind = [0u8; 1];
                    if recv.read_exact(&mut kind).await.is_err() {
                        continue;
                    }
                    if StreamKind::from_byte(kind[0]) == Some(StreamKind::File) {
                        if !self.identity.is_trusted(&peer_fp) {
                            warn!(device_id = %device_id, "拒绝未信任设备的文件流");
                            continue;
                        }
                        let handler = self
                            .on_file
                            .read()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .clone();
                        if let Some(cb) = handler {
                            let from_id = device_id.clone();
                            tokio::spawn(async move {
                                cb(from_id, send, recv);
                            });
                        }
                    } else {
                        debug!(stream_kind = kind[0], "忽略未知扩展双向流");
                    }
                }
                uni = conn.accept_uni() => {
                    let Ok(mut recv) = uni else { break };
                    let mut kind = [0u8; 1];
                    if recv.read_exact(&mut kind).await.is_err() {
                        continue;
                    }
                    match StreamKind::from_byte(kind[0]) {
                        Some(StreamKind::Input) => {
                            if !self.identity.is_trusted(&peer_fp) {
                                warn!(device_id = %device_id, "拒绝未信任设备的输入流");
                                continue;
                            }
                            let mgr = self.clone();
                            let from_id = device_id.clone();
                            tokio::spawn(async move {
                                mgr.read_input_stream(from_id, recv).await;
                            });
                        }
                        Some(StreamKind::RemoteDesktop) => {
                            if !self.identity.is_trusted(&peer_fp) {
                                warn!(device_id = %device_id, "拒绝未信任设备的远程桌面视频流");
                                continue;
                            }
                            let mgr = self.clone();
                            let from_id = device_id.clone();
                            tokio::spawn(async move {
                                mgr.read_remote_stream(from_id, recv).await;
                            });
                        }
                        _ => {
                            debug!(stream_kind = kind[0], "忽略未知单向流类型");
                        }
                    }
                }
            }
        }
    }

    async fn read_input_stream(self: Arc<Self>, from_id: String, mut recv: RecvStream) {
        loop {
            let mut header = [0u8; FRAME_HEADER_LEN];
            if recv.read_exact(&mut header).await.is_err() {
                break;
            }
            let Ok(body_len) = decode_header(header) else {
                break;
            };
            let mut body = vec![0u8; body_len];
            if recv.read_exact(&mut body).await.is_err() {
                break;
            }
            let Ok(ev) = decode_payload::<InputEvent>(&body) else {
                continue;
            };
            let handler = self
                .on_input
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            if let Some(cb) = handler {
                cb(from_id.clone(), ev);
            }
        }
    }

    async fn read_remote_stream(self: Arc<Self>, from_id: String, mut recv: RecvStream) {
        loop {
            let mut len_buf = [0u8; 4];
            if recv.read_exact(&mut len_buf).await.is_err() {
                break;
            }
            let body_len = u32::from_be_bytes(len_buf) as usize;
            if body_len == 0 || body_len > MAX_REMOTE_FRAME_BYTES {
                break;
            }
            let mut body = vec![0u8; body_len];
            if recv.read_exact(&mut body).await.is_err() {
                break;
            }
            let Ok(frame) = decode_remote_frame(&body) else {
                continue;
            };
            let handler = self
                .on_remote_frame
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone();
            if let Some(cb) = handler {
                cb(from_id.clone(), frame);
            }
        }
    }
}

async fn run_outbound_input_stream(
    conn: Connection,
    mut rx: mpsc::Receiver<InputEvent>,
    shutdown: CancellationToken,
) {
    let mut stream: Option<SendStream> = None;
    loop {
        tokio::select! {
            () = shutdown.cancelled() => break,
            ev = rx.recv() => {
                let Some(ev) = ev else { break };
                let Ok(bytes) = encode_frame(&ev) else { continue };
                if stream.is_none() {
                    match conn.open_uni().await {
                        Ok(mut s) => {
                            if s.write_all(&[StreamKind::Input.to_byte()]).await.is_err() {
                                continue;
                            }
                            stream = Some(s);
                        }
                        Err(_) => continue,
                    }
                }
                if let Some(s) = stream.as_mut()
                    && s.write_all(&bytes).await.is_err()
                {
                    stream = None;
                }
            }
        }
    }
}

fn bind_endpoint(
    preferred_port: u16,
    server_cfg: quinn::ServerConfig,
) -> Result<(Endpoint, u16), NetError> {
    if preferred_port == 0 {
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0);
        let ep = Endpoint::server(server_cfg, addr)?;
        let port = ep.local_addr()?.port();
        return Ok((ep, port));
    }

    let start = if preferred_port == 0 {
        DEFAULT_PORT
    } else {
        preferred_port
    };
    let mut last_err = None;
    for port in start..start.saturating_add(20) {
        let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port);
        match Endpoint::server(server_cfg.clone(), addr) {
            Ok(ep) => return Ok((ep, port)),
            Err(err) => last_err = Some(err),
        }
    }
    Err(NetError::Io(last_err.unwrap_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::AddrInUse, "无法绑定 QUIC 端口")
    })))
}

fn extract_peer_fingerprint(conn: &Connection) -> Result<String, NetError> {
    let identity = conn
        .peer_identity()
        .ok_or_else(|| NetError::Tls("缺少对端 TLS 证书".to_owned()))?;
    let certs = identity
        .downcast::<Vec<CertificateDer<'static>>>()
        .map_err(|_| NetError::Tls("无法解析对端证书链".to_owned()))?;
    let leaf = certs
        .first()
        .ok_or_else(|| NetError::Tls("对端证书链为空".to_owned()))?;
    Ok(fingerprint_der(leaf.as_ref()))
}

fn to_unix_secs(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn now_unix_secs() -> i64 {
    to_unix_secs(SystemTime::now())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use uuid::Uuid;

    async fn spawn_test_peer(
        name: &str,
        hb: Duration,
    ) -> (
        std::path::PathBuf,
        Arc<IdentityStore>,
        Arc<RwLock<ClusterState>>,
        Arc<SessionManager>,
    ) {
        let dir = std::env::temp_dir().join(format!("sharescreen-sess-{}", Uuid::new_v4()));
        let id = Arc::new(IdentityStore::load_or_create(&dir, name).expect("identity"));
        let display = DisplayInfo {
            id: 1,
            width: 2560,
            height: 1440,
            origin_x: 0,
            origin_y: 0,
            scale_factor_milli: 2000,
            primary: true,
        };
        let cluster = Arc::new(RwLock::new(ClusterState::new(
            id.device_id(),
            id.name(),
            "macos",
            id.fingerprint(),
            vec![display.clone()],
        )));
        let notify = Arc::new(Notify::new());
        let mgr = SessionManager::start_with_heartbeat(
            0,
            hb,
            id.clone(),
            cluster.clone(),
            vec![display],
            notify,
        )
        .expect("start session manager");
        (dir, id, cluster, mgr)
    }

    #[tokio::test]
    async fn pairing_syncs_cluster_and_trusted_reconnects() {
        let (dir_a, id_a, cluster_a, mgr_a) = spawn_test_peer("MacA", Duration::from_secs(2)).await;
        let (dir_b, id_b, cluster_b, mgr_b) = spawn_test_peer("WinB", Duration::from_secs(2)).await;

        // 未配对直接连接应被拒绝。
        let untrusted = mgr_b.connect("127.0.0.1", mgr_a.port(), None).await;
        assert!(untrusted.is_err());

        // 生成配对码：错码应失败，正码应成功。
        let (code, _) = mgr_a.begin_pairing();
        let wrong = mgr_b
            .connect("127.0.0.1", mgr_a.port(), Some("000000"))
            .await;
        assert!(wrong.is_err());

        let peer_id = mgr_b
            .connect("127.0.0.1", mgr_a.port(), Some(&code))
            .await
            .expect("pair with valid code");
        assert_eq!(peer_id, id_a.device_id());

        // 等待集群同步落地，校验双方互信且显示器信息已交换。
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert!(id_a.is_trusted(id_b.fingerprint()));
        assert!(id_b.is_trusted(id_a.fingerprint()));
        let members_a = cluster_a.read().expect("lock").members();
        assert_eq!(members_a.len(), 2);
        assert!(
            members_a
                .iter()
                .any(|m| m.device_id == id_b.device_id() && m.displays[0].width == 2560)
        );
        // 双方应对唯一主控达成一致（无双主脑）。
        assert_eq!(
            cluster_a.read().expect("lock").controller_id(),
            cluster_b.read().expect("lock").controller_id()
        );

        // 模拟重启 B 后使用已持久化信任直接免配对重连。
        mgr_b.stop();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let id_b_reloaded =
            Arc::new(IdentityStore::load_or_create(&dir_b, "WinB").expect("reload"));
        let cluster_b2 = Arc::new(RwLock::new(ClusterState::new(
            id_b_reloaded.device_id(),
            id_b_reloaded.name(),
            "windows",
            id_b_reloaded.fingerprint(),
            vec![],
        )));
        let mgr_b2 = SessionManager::start_with_heartbeat(
            0,
            Duration::from_secs(2),
            id_b_reloaded,
            cluster_b2,
            vec![],
            Arc::new(Notify::new()),
        )
        .expect("restart B");
        let reconnected = mgr_b2
            .connect("127.0.0.1", mgr_a.port(), None)
            .await
            .expect("auto reconnect trusted peer");
        assert_eq!(reconnected, id_a.device_id());

        mgr_b2.stop();
        mgr_a.stop();
        let _ = fs::remove_dir_all(&dir_a);
        let _ = fs::remove_dir_all(&dir_b);
    }

    #[tokio::test]
    async fn disconnect_marks_peer_offline_and_recovers_controller() {
        let (dir_a, id_a, cluster_a, mgr_a) =
            spawn_test_peer("NodeA", Duration::from_millis(100)).await;
        let (dir_b, _id_b, cluster_b, mgr_b) =
            spawn_test_peer("NodeB", Duration::from_millis(100)).await;

        let (code, _) = mgr_a.begin_pairing();
        mgr_b
            .connect("127.0.0.1", mgr_a.port(), Some(&code))
            .await
            .expect("pair");
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(mgr_b.connected_ids().len(), 1);

        // 停止 A，验证 B 检测到断线并标记 A 离线（且若 A 是主控则 B 接管）。
        mgr_a.stop();
        tokio::time::sleep(Duration::from_millis(350)).await;

        assert!(mgr_b.connected_ids().is_empty());
        let snap_b = cluster_b.read().expect("lock");
        assert!(snap_b.is_controller());
        assert!(
            snap_b
                .members()
                .iter()
                .any(|m| m.device_id == id_a.device_id() && !m.online)
        );
        drop(snap_b);
        drop(cluster_a);

        mgr_b.stop();
        let _ = fs::remove_dir_all(&dir_a);
        let _ = fs::remove_dir_all(&dir_b);
    }
}
