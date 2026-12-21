//! 远程桌面推流、绝对坐标输入映射、自适应码率（ABR）、多显示器切换与双向剪贴板同步。

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use serde::{Deserialize, Serialize};
use sharescreen_capture::{
    capture_display, encode_jpeg, read_clipboard_text, sample_frame_hash, write_clipboard_text,
};
use sharescreen_input::PlatformInput;
use sharescreen_net::session::SessionManager;
use sharescreen_proto::input::InputKind;
use sharescreen_proto::remote::{
    RemoteCodec, RemoteDesktopStatus, RemoteFrame, RemoteInputEvent, RemoteQualityPreset,
    encode_remote_frame,
};
use sharescreen_proto::{ControlMessage, DisplayInfo};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

use crate::NodeError;

/// 推送给前端渲染的远程桌面帧事件载荷。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteFrameUi {
    pub peer_id: String,
    pub display_id: u32,
    pub width: u16,
    pub height: u16,
    pub src_width: u32,
    pub src_height: u32,
    pub quality: u8,
    pub kbps: u32,
    pub rtt_ms: u32,
    pub data_base64: String,
}

/// 远程桌面帧回调类型（由 `src-tauri` 挂载并转发到前端窗口）。
pub type RemoteFrameUiHandler = Arc<dyn Fn(RemoteFrameUi) + Send + Sync>;

#[derive(Clone)]
struct HostStreamConfig {
    display_id: u32,
    max_width: u16,
    fps: u8,
    quality: u8,
}

struct HostStreamHandle {
    config: Arc<RwLock<HostStreamConfig>>,
    stop: CancellationToken,
}

/// 远程桌面与剪贴板协调器。
pub struct RemoteCoordinator {
    sessions: Arc<SessionManager>,
    input: Arc<PlatformInput>,
    displays: Vec<DisplayInfo>,
    on_change: Arc<Notify>,
    host_streams: Mutex<HashMap<String, HostStreamHandle>>,
    viewer_status: RwLock<RemoteDesktopStatus>,
    viewer_abr_stop: Mutex<Option<CancellationToken>>,
    on_frame_ui: RwLock<Option<RemoteFrameUiHandler>>,
    bytes_window: AtomicU64,
    last_kbps: AtomicU64,
    clipboard_enabled: AtomicBool,
    clipboard_seq: AtomicU64,
    last_clipboard_hash: AtomicU64,
    runtime: tokio::runtime::Handle,
    shutdown: CancellationToken,
}

impl RemoteCoordinator {
    /// 创建并挂载控制面/视频流回调与后台剪贴板同步任务。
    pub fn start(
        sessions: Arc<SessionManager>,
        input: Arc<PlatformInput>,
        displays: Vec<DisplayInfo>,
        on_change: Arc<Notify>,
        shutdown: CancellationToken,
    ) -> Arc<Self> {
        let coord = Arc::new(Self {
            sessions: sessions.clone(),
            input,
            displays: if displays.is_empty() {
                vec![DisplayInfo::default_primary()]
            } else {
                displays
            },
            on_change,
            host_streams: Mutex::new(HashMap::new()),
            viewer_status: RwLock::new(RemoteDesktopStatus {
                clipboard_sync: true,
                ..Default::default()
            }),
            viewer_abr_stop: Mutex::new(None),
            on_frame_ui: RwLock::new(None),
            bytes_window: AtomicU64::new(0),
            last_kbps: AtomicU64::new(0),
            clipboard_enabled: AtomicBool::new(true),
            clipboard_seq: AtomicU64::new(1),
            last_clipboard_hash: AtomicU64::new(0),
            runtime: tokio::runtime::Handle::current(),
            shutdown: shutdown.clone(),
        });

        let ctrl_coord = coord.clone();
        sessions.set_remote_control_handler(Arc::new(move |from_id, msg| {
            ctrl_coord.handle_control(&from_id, msg);
        }));

        let frame_coord = coord.clone();
        sessions.set_remote_frame_handler(Arc::new(move |from_id, frame| {
            frame_coord.handle_incoming_frame(&from_id, frame);
        }));

        let clip_coord = coord.clone();
        tokio::spawn(async move {
            clip_coord.clipboard_poll_loop().await;
        });

        coord
    }

    /// 注册前端帧渲染回调。
    pub fn set_frame_handler(&self, handler: RemoteFrameUiHandler) {
        let mut guard = self
            .on_frame_ui
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = Some(handler);
    }

    /// 返回当前远程桌面状态快照。
    #[must_use]
    pub fn status(&self) -> RemoteDesktopStatus {
        let mut snap = self
            .viewer_status
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        snap.clipboard_sync = self.clipboard_enabled.load(Ordering::Relaxed);
        if snap.active && !snap.peer_id.is_empty() {
            snap.rtt_ms = self.sessions.peer_rtt_ms(&snap.peer_id).unwrap_or(0);
            snap.kbps = u32::try_from(self.last_kbps.load(Ordering::Relaxed)).unwrap_or(u32::MAX);
        }
        snap
    }

    /// 开启/关闭双向剪贴板同步。
    pub fn set_clipboard_sync(&self, enabled: bool) -> RemoteDesktopStatus {
        self.clipboard_enabled.store(enabled, Ordering::Relaxed);
        if let Ok(mut guard) = self.viewer_status.write() {
            guard.clipboard_sync = enabled;
        }
        self.on_change.notify_waiters();
        self.status()
    }

    /// 作为观看端请求开启对端远程桌面。
    ///
    /// # Errors
    /// 对端不在线或控制消息发送失败时返回 [`NodeError`]。
    pub fn start_viewer(
        self: &Arc<Self>,
        peer_id: &str,
        peer_name: &str,
        displays: Vec<DisplayInfo>,
        display_id: Option<u32>,
        preset: RemoteQualityPreset,
    ) -> Result<RemoteDesktopStatus, NodeError> {
        self.stop_viewer();

        let target_display = display_id.unwrap_or_else(|| {
            displays
                .iter()
                .find(|d| d.primary)
                .or_else(|| displays.first())
                .map_or(0, |d| d.id)
        });
        let (max_width, fps, quality) = preset.params();

        self.sessions.send_control_to(
            peer_id,
            ControlMessage::RemoteStart {
                display_id: target_display,
                max_width,
                fps,
                quality,
            },
        )?;

        {
            let mut st = self
                .viewer_status
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            st.active = true;
            st.peer_id = peer_id.to_owned();
            st.peer_name = peer_name.to_owned();
            st.display_id = target_display;
            st.displays = displays;
            st.fps = fps;
            st.quality = quality;
            st.preset = preset;
            st.kbps = 0;
            st.rtt_ms = self.sessions.peer_rtt_ms(peer_id).unwrap_or(0);
            st.clipboard_sync = self.clipboard_enabled.load(Ordering::Relaxed);
        }

        let abr_stop = self.shutdown.child_token();
        if let Ok(mut guard) = self.viewer_abr_stop.lock() {
            *guard = Some(abr_stop.clone());
        }
        let abr_coord = self.clone();
        let peer_owned = peer_id.to_owned();
        self.runtime.spawn(async move {
            abr_coord.viewer_abr_loop(peer_owned, abr_stop).await;
        });

        self.on_change.notify_waiters();
        Ok(self.status())
    }

    /// 切换观看端当前显示的目标显示器或画质档位（支持多显示器与手动/自动码率）。
    ///
    /// # Errors
    /// 当前未处于远程桌面会话或控制消息发送失败时返回 [`NodeError`]。
    pub fn adjust_viewer(
        &self,
        display_id: Option<u32>,
        preset: Option<RemoteQualityPreset>,
    ) -> Result<RemoteDesktopStatus, NodeError> {
        let (peer_id, new_disp, new_preset) = {
            let mut st = self
                .viewer_status
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !st.active || st.peer_id.is_empty() {
                return Err(NodeError::InvalidArgument(
                    "当前未开启远程桌面会话".to_owned(),
                ));
            }
            if let Some(d) = display_id {
                st.display_id = d;
            }
            if let Some(p) = preset {
                st.preset = p;
                let (_, fps, quality) = p.params();
                st.fps = fps;
                st.quality = quality;
            }
            (st.peer_id.clone(), st.display_id, st.preset)
        };

        let (max_width, fps, quality) = new_preset.params();
        self.sessions.send_control_to(
            &peer_id,
            ControlMessage::RemoteAdjust {
                display_id: new_disp,
                max_width,
                fps,
                quality,
            },
        )?;
        self.on_change.notify_waiters();
        Ok(self.status())
    }

    /// 停止当前远程桌面观看会话。
    pub fn stop_viewer(&self) -> RemoteDesktopStatus {
        if let Ok(mut guard) = self.viewer_abr_stop.lock()
            && let Some(tok) = guard.take()
        {
            tok.cancel();
        }
        let prev_peer = {
            let mut st = self
                .viewer_status
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let peer = if st.active && !st.peer_id.is_empty() {
                Some(st.peer_id.clone())
            } else {
                None
            };
            st.active = false;
            st.peer_id.clear();
            st.peer_name.clear();
            st.displays.clear();
            st.width = 0;
            st.height = 0;
            st.kbps = 0;
            peer
        };
        if let Some(peer_id) = prev_peer {
            let _ = self
                .sessions
                .send_control_to(&peer_id, ControlMessage::RemoteStop);
        }
        self.last_kbps.store(0, Ordering::Relaxed);
        self.on_change.notify_waiters();
        self.status()
    }

    /// 将远程桌面窗口内的鼠标/键盘事件转发给被控端。
    ///
    /// # Errors
    /// 未激活远程桌面或发送失败时返回 [`NodeError`]。
    pub fn send_input(&self, event: RemoteInputEvent) -> Result<(), NodeError> {
        let peer_id = {
            let st = self
                .viewer_status
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !st.active || st.peer_id.is_empty() {
                return Err(NodeError::InvalidArgument("远程桌面未连接".to_owned()));
            }
            st.peer_id.clone()
        };
        self.sessions
            .send_control_to(&peer_id, ControlMessage::RemoteInput(event))?;
        Ok(())
    }

    fn handle_control(self: &Arc<Self>, from_id: &str, msg: ControlMessage) {
        match msg {
            ControlMessage::RemoteStart {
                display_id,
                max_width,
                fps,
                quality,
            } => {
                self.start_host_stream(from_id, display_id, max_width, fps, quality);
            }
            ControlMessage::RemoteAdjust {
                display_id,
                max_width,
                fps,
                quality,
            } => {
                if let Ok(guard) = self.host_streams.lock()
                    && let Some(handle) = guard.get(from_id)
                    && let Ok(mut cfg) = handle.config.write()
                {
                    cfg.display_id = display_id;
                    cfg.max_width = max_width.max(320);
                    cfg.fps = fps.clamp(5, 30);
                    cfg.quality = quality.clamp(15, 95);
                }
            }
            ControlMessage::RemoteStop => {
                self.stop_host_stream(from_id);
            }
            ControlMessage::RemoteInput(ev) => {
                self.inject_remote_input(ev);
            }
            ControlMessage::ClipboardSync { seq: _, text } => {
                if !self.clipboard_enabled.load(Ordering::Relaxed) || text.is_empty() {
                    return;
                }
                let hash = sample_frame_hash(text.as_bytes());
                self.last_clipboard_hash.store(hash, Ordering::Relaxed);
                if let Err(err) = write_clipboard_text(&text) {
                    debug!(error = %err, "写入同步剪贴板失败");
                }
            }
            _ => {}
        }
    }

    fn start_host_stream(
        self: &Arc<Self>,
        peer_id: &str,
        display_id: u32,
        max_width: u16,
        fps: u8,
        quality: u8,
    ) {
        self.stop_host_stream(peer_id);

        let config = Arc::new(RwLock::new(HostStreamConfig {
            display_id,
            max_width: max_width.max(320),
            fps: fps.clamp(5, 30),
            quality: quality.clamp(15, 95),
        }));
        let stop = self.shutdown.child_token();
        if let Ok(mut guard) = self.host_streams.lock() {
            guard.insert(
                peer_id.to_owned(),
                HostStreamHandle {
                    config: config.clone(),
                    stop: stop.clone(),
                },
            );
        }

        let sessions = self.sessions.clone();
        let displays = self.displays.clone();
        let target_peer = peer_id.to_owned();
        self.runtime.spawn(async move {
            let Ok(mut send) = sessions.open_remote_stream(&target_peer).await else {
                warn!(peer_id = %target_peer, "打开远程桌面推流通道失败");
                return;
            };
            let mut seq: u64 = 0;
            let mut last_hash: u64 = 0;
            let mut last_display_id = display_id;

            loop {
                if stop.is_cancelled() {
                    break;
                }
                let cfg = config
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone();
                if cfg.display_id != last_display_id {
                    last_hash = 0;
                    last_display_id = cfg.display_id;
                }

                let display = displays
                    .iter()
                    .find(|d| d.id == cfg.display_id)
                    .or_else(|| displays.iter().find(|d| d.primary))
                    .or_else(|| displays.first())
                    .cloned()
                    .unwrap_or_else(DisplayInfo::default_primary);

                let max_w = cfg.max_width;
                let q = cfg.quality;
                let disp_clone = display.clone();
                let encoded = tokio::task::spawn_blocking(move || {
                    let raw = capture_display(&disp_clone)?;
                    encode_jpeg(&raw, &disp_clone, max_w, q)
                })
                .await;

                match encoded {
                    Ok(Ok(enc)) => {
                        if enc.hash != last_hash || seq == 0 {
                            last_hash = enc.hash;
                            seq = seq.saturating_add(1);
                            let frame = RemoteFrame {
                                seq,
                                display_id: display.id,
                                width: enc.width,
                                height: enc.height,
                                src_width: enc.src_width,
                                src_height: enc.src_height,
                                codec: RemoteCodec::Jpeg,
                                quality: q,
                                timestamp_ms: now_ms(),
                                data: enc.jpeg,
                            };
                            if let Ok(packet) = encode_remote_frame(&frame)
                                && send.write_all(&packet).await.is_err()
                            {
                                break;
                            }
                        }
                    }
                    Ok(Err(err)) => {
                        warn!(error = %err, "远程桌面抓屏失败，稍后重试");
                        tokio::time::sleep(Duration::from_millis(500)).await;
                        continue;
                    }
                    Err(_) => break,
                }

                let interval_ms = (1000 / u64::from(cfg.fps.max(1))).max(30);
                tokio::select! {
                    () = stop.cancelled() => break,
                    () = tokio::time::sleep(Duration::from_millis(interval_ms)) => {}
                }
            }
            let _ = send.finish();
        });
    }

    fn stop_host_stream(&self, peer_id: &str) {
        if let Ok(mut guard) = self.host_streams.lock()
            && let Some(handle) = guard.remove(peer_id)
        {
            handle.stop.cancel();
        }
    }

    fn inject_remote_input(&self, ev: RemoteInputEvent) {
        let inject_kind = |kind: InputKind| {
            let _ = self.input.inject(&kind);
        };
        match ev {
            RemoteInputEvent::MoveAbs {
                display_id,
                norm_x_milli,
                norm_y_milli,
            } => {
                let (x, y) = self.map_normalized_coords(display_id, norm_x_milli, norm_y_milli);
                inject_kind(InputKind::MoveAbs { x, y, norm: false });
            }
            RemoteInputEvent::Button {
                display_id,
                norm_x_milli,
                norm_y_milli,
                button,
                down,
            } => {
                let (x, y) = self.map_normalized_coords(display_id, norm_x_milli, norm_y_milli);
                inject_kind(InputKind::MoveAbs { x, y, norm: false });
                inject_kind(InputKind::Button { button, down });
            }
            RemoteInputEvent::Wheel { delta_x, delta_y } => {
                inject_kind(InputKind::Wheel {
                    dx: f64::from(delta_x),
                    dy: f64::from(delta_y),
                });
            }
            RemoteInputEvent::Key { code, down } => {
                inject_kind(InputKind::Key { code, down });
            }
        }
    }

    fn map_normalized_coords(
        &self,
        display_id: u32,
        norm_x_milli: u16,
        norm_y_milli: u16,
    ) -> (f64, f64) {
        let disp = self
            .displays
            .iter()
            .find(|d| d.id == display_id)
            .or_else(|| self.displays.iter().find(|d| d.primary))
            .or_else(|| self.displays.first())
            .cloned()
            .unwrap_or_else(DisplayInfo::default_primary);
        let nx = f64::from(norm_x_milli.min(10000)) / 10000.0;
        let ny = f64::from(norm_y_milli.min(10000)) / 10000.0;
        let x = f64::from(disp.origin_x) + f64::from(disp.width.max(1)) * nx;
        let y = f64::from(disp.origin_y) + f64::from(disp.height.max(1)) * ny;
        (x, y)
    }

    fn handle_incoming_frame(&self, from_id: &str, frame: RemoteFrame) {
        let (is_active, rtt_ms) = {
            let mut st = self
                .viewer_status
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !st.active || st.peer_id != from_id {
                return;
            }
            st.width = frame.width;
            st.height = frame.height;
            st.quality = frame.quality;
            (true, self.sessions.peer_rtt_ms(from_id).unwrap_or(0))
        };
        if !is_active {
            return;
        }

        self.bytes_window
            .fetch_add(frame.data.len() as u64, Ordering::Relaxed);
        let kbps = u32::try_from(self.last_kbps.load(Ordering::Relaxed)).unwrap_or(u32::MAX);

        let handler = self
            .on_frame_ui
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(cb) = handler {
            let b64 = BASE64_STANDARD.encode(&frame.data);
            cb(RemoteFrameUi {
                peer_id: from_id.to_owned(),
                display_id: frame.display_id,
                width: frame.width,
                height: frame.height,
                src_width: frame.src_width,
                src_height: frame.src_height,
                quality: frame.quality,
                kbps,
                rtt_ms,
                data_base64: b64,
            });
        }
    }

    async fn viewer_abr_loop(&self, peer_id: String, stop: CancellationToken) {
        let mut ticker = tokio::time::interval(Duration::from_secs(2));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        ticker.tick().await;

        let mut tier: u8 = 0; // 0: High (1600,24,75), 1: Balanced (1280,18,60), 2: Low (960,12,45)
        let mut healthy_ticks: u8 = 0;

        loop {
            tokio::select! {
                () = stop.cancelled() => break,
                _ = ticker.tick() => {
                    let bytes = self.bytes_window.swap(0, Ordering::Relaxed);
                    let kbps = (bytes * 8) / 2000;
                    self.last_kbps.store(kbps, Ordering::Relaxed);

                    let (preset, display_id) = {
                        let st = self
                            .viewer_status
                            .read()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if !st.active || st.peer_id != peer_id {
                            break;
                        }
                        (st.preset, st.display_id)
                    };

                    if preset != RemoteQualityPreset::Auto {
                        continue;
                    }

                    let rtt = self.sessions.peer_rtt_ms(&peer_id).unwrap_or(0);
                    let next_tier = if rtt > 140 {
                        healthy_ticks = 0;
                        (tier + 1).min(2)
                    } else if rtt < 50 && tier > 0 {
                        healthy_ticks = healthy_ticks.saturating_add(1);
                        if healthy_ticks >= 3 {
                            healthy_ticks = 0;
                            tier - 1
                        } else {
                            tier
                        }
                    } else {
                        healthy_ticks = 0;
                        tier
                    };

                    if next_tier != tier {
                        tier = next_tier;
                        let (max_width, fps, quality) = match tier {
                            0 => RemoteQualityPreset::High.params(),
                            1 => RemoteQualityPreset::Balanced.params(),
                            _ => RemoteQualityPreset::Low.params(),
                        };
                        if let Ok(mut st) = self.viewer_status.write() {
                            st.fps = fps;
                            st.quality = quality;
                        }
                        let _ = self.sessions.send_control_to(
                            &peer_id,
                            ControlMessage::RemoteAdjust {
                                display_id,
                                max_width,
                                fps,
                                quality,
                            },
                        );
                    }
                }
            }
        }
    }

    async fn clipboard_poll_loop(&self) {
        let mut ticker = tokio::time::interval(Duration::from_millis(800));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        loop {
            tokio::select! {
                () = self.shutdown.cancelled() => break,
                _ = ticker.tick() => {
                    if !self.clipboard_enabled.load(Ordering::Relaxed) {
                        continue;
                    }
                    if self.sessions.connected_ids().is_empty() {
                        continue;
                    }
                    let Some(text) = read_clipboard_text() else {
                        continue;
                    };
                    if text.is_empty() || text.len() > 64 * 1024 {
                        continue;
                    }
                    let hash = sample_frame_hash(text.as_bytes());
                    let prev = self.last_clipboard_hash.swap(hash, Ordering::Relaxed);
                    if prev != 0 && prev != hash {
                        let seq = self.clipboard_seq.fetch_add(1, Ordering::Relaxed);
                        self.sessions.broadcast_clipboard(seq, &text);
                    }
                }
            }
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}
