//! 局域网设备发现：mDNS-SD（`_sharescreen._udp.local.`）+ UDP 广播兜底。
//!
//! 所有后台任务均监听 `CancellationToken`，停止时释放广播/浏览资源并退出。

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use serde::{Deserialize, Serialize};
use sharescreen_proto::{BROADCAST_PORT, MDNS_SERVICE_TYPE, PROTOCOL_MAJOR_VERSION};
use tokio::net::UdpSocket;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

/// 局域网中发现到的对端设备条目。
#[derive(Debug, Clone)]
pub struct DiscoveredPeer {
    /// 设备唯一标识。
    pub device_id: String,
    /// 设备可读名称。
    pub name: String,
    /// 可拨号的局域网 IP 字符串。
    pub host: String,
    /// QUIC 监听端口。
    pub port: u16,
    /// 设备证书 SHA-256 指纹。
    pub fingerprint: String,
    /// 发现渠道（`mdns` 或 `udp`）。
    pub source: String,
    /// 最近一次收到公告的时间，用于超时老化。
    pub last_seen: Instant,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UdpBeacon {
    device_id: String,
    name: String,
    fingerprint: String,
    port: u16,
    version: u16,
}

const PEER_TTL: Duration = Duration::from_secs(15);

/// 局域网发现服务。
pub struct DiscoveryService {
    self_id: String,
    peers: Arc<RwLock<BTreeMap<String, DiscoveredPeer>>>,
    shutdown: CancellationToken,
    mdns: Option<ServiceDaemon>,
}

impl DiscoveryService {
    /// 启动 mDNS 注册/浏览与 UDP 广播兜底；单个渠道受限时自动降级不阻断启动。
    #[must_use]
    pub fn start(
        self_id: String,
        self_name: String,
        self_fingerprint: String,
        port: u16,
        on_change: Arc<Notify>,
    ) -> Self {
        let peers = Arc::new(RwLock::new(BTreeMap::new()));
        let shutdown = CancellationToken::new();

        let mdns = start_mdns(
            &self_id,
            &self_name,
            &self_fingerprint,
            port,
            peers.clone(),
            shutdown.clone(),
            on_change.clone(),
        );

        start_udp_broadcast(
            self_id.clone(),
            self_name,
            self_fingerprint,
            port,
            peers.clone(),
            shutdown.clone(),
            on_change.clone(),
        );

        start_prune_loop(peers.clone(), shutdown.clone(), on_change);

        Self {
            self_id,
            peers,
            shutdown,
            mdns,
        }
    }

    /// 返回当前活跃的已发现对端列表（不含本机）。
    #[must_use]
    pub fn peers(&self) -> Vec<DiscoveredPeer> {
        let now = Instant::now();
        let guard = self
            .peers
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .values()
            .filter(|p| p.device_id != self.self_id && now.duration_since(p.last_seen) <= PEER_TTL)
            .cloned()
            .collect()
    }

    /// 停止全部发现任务与 mDNS 守护线程。
    pub fn stop(&self) {
        self.shutdown.cancel();
        if let Some(daemon) = &self.mdns {
            let _ = daemon.shutdown();
        }
    }
}

impl Drop for DiscoveryService {
    fn drop(&mut self) {
        self.stop();
    }
}

fn start_mdns(
    self_id: &str,
    self_name: &str,
    self_fingerprint: &str,
    port: u16,
    peers: Arc<RwLock<BTreeMap<String, DiscoveredPeer>>>,
    shutdown: CancellationToken,
    on_change: Arc<Notify>,
) -> Option<ServiceDaemon> {
    let daemon = match ServiceDaemon::new() {
        Ok(d) => d,
        Err(err) => {
            warn!(error = %err, "初始化 mDNS 守护失败，已降级为 UDP 广播");
            return None;
        }
    };

    let instance_name = format!(
        "shareScreen-{}",
        self_id.chars().take(8).collect::<String>()
    );
    let host_name = format!("{instance_name}.local.");
    let props = [
        ("id", self_id),
        ("name", self_name),
        ("fp", self_fingerprint),
        ("v", "1"),
    ];
    match ServiceInfo::new(
        MDNS_SERVICE_TYPE,
        &instance_name,
        &host_name,
        "",
        port,
        &props[..],
    ) {
        Ok(info) => {
            let info = info.enable_addr_auto();
            if let Err(err) = daemon.register(info) {
                warn!(error = %err, "注册 mDNS 服务失败");
            }
        }
        Err(err) => warn!(error = %err, "构造 mDNS ServiceInfo 失败"),
    }

    if let Ok(receiver) = daemon.browse(MDNS_SERVICE_TYPE) {
        let own_id = self_id.to_owned();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => break,
                    event = receiver.recv_async() => {
                        let Ok(ev) = event else { break };
                        if let ServiceEvent::ServiceResolved(info) = ev {
                            let id = info.get_property_val_str("id").unwrap_or_default().to_owned();
                            if id.is_empty() || id == own_id {
                                continue;
                            }
                            let name = info.get_property_val_str("name").unwrap_or(&id).to_owned();
                            let fp = info.get_property_val_str("fp").unwrap_or_default().to_owned();
                            let host = pick_best_ip(info.get_addresses().iter().copied());
                            if let Some(host) = host {
                                upsert_peer(&peers, DiscoveredPeer {
                                    device_id: id,
                                    name,
                                    host,
                                    port: info.get_port(),
                                    fingerprint: fp,
                                    source: "mdns".to_owned(),
                                    last_seen: Instant::now(),
                                });
                                on_change.notify_waiters();
                            }
                        }
                    }
                }
            }
        });
    }

    Some(daemon)
}

fn start_udp_broadcast(
    self_id: String,
    self_name: String,
    self_fingerprint: String,
    port: u16,
    peers: Arc<RwLock<BTreeMap<String, DiscoveredPeer>>>,
    shutdown: CancellationToken,
    on_change: Arc<Notify>,
) {
    let beacon = UdpBeacon {
        device_id: self_id.clone(),
        name: self_name,
        fingerprint: self_fingerprint,
        port,
        version: PROTOCOL_MAJOR_VERSION,
    };
    let payload = match serde_json::to_vec(&beacon) {
        Ok(bytes) => bytes,
        Err(_) => return,
    };

    // 发送端：绑定随机端口定时向 255.255.255.255:17891 广播。
    let send_shutdown = shutdown.clone();
    tokio::spawn(async move {
        let Ok(sock) = UdpSocket::bind("0.0.0.0:0").await else {
            return;
        };
        let _ = sock.set_broadcast(true);
        let dest = SocketAddr::from(([255, 255, 255, 255], BROADCAST_PORT));
        let mut ticker = tokio::time::interval(Duration::from_secs(3));
        loop {
            tokio::select! {
                () = send_shutdown.cancelled() => break,
                _ = ticker.tick() => {
                    let _ = sock.send_to(&payload, dest).await;
                }
            }
        }
    });

    // 接收端：监听 0.0.0.0:17891；端口已被同机其他实例占用时静默跳过。
    tokio::spawn(async move {
        let Ok(sock) = UdpSocket::bind(("0.0.0.0", BROADCAST_PORT)).await else {
            debug!(port = BROADCAST_PORT, "UDP 广播接收端口已占用，仅使用 mDNS");
            return;
        };
        let mut buf = [0u8; 2048];
        loop {
            tokio::select! {
                () = shutdown.cancelled() => break,
                res = sock.recv_from(&mut buf) => {
                    let Ok((n, addr)) = res else { continue };
                    let Ok(msg) = serde_json::from_slice::<UdpBeacon>(&buf[..n]) else { continue };
                    if msg.version != PROTOCOL_MAJOR_VERSION || msg.device_id.is_empty() || msg.device_id == self_id {
                        continue;
                    }
                    upsert_peer(&peers, DiscoveredPeer {
                        device_id: msg.device_id,
                        name: msg.name,
                        host: addr.ip().to_string(),
                        port: msg.port,
                        fingerprint: msg.fingerprint,
                        source: "udp".to_owned(),
                        last_seen: Instant::now(),
                    });
                    on_change.notify_waiters();
                }
            }
        }
    });
}

fn start_prune_loop(
    peers: Arc<RwLock<BTreeMap<String, DiscoveredPeer>>>,
    shutdown: CancellationToken,
    on_change: Arc<Notify>,
) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(5));
        loop {
            tokio::select! {
                () = shutdown.cancelled() => break,
                _ = ticker.tick() => {
                    let now = Instant::now();
                    let removed = {
                        let mut guard = peers
                            .write()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        let before = guard.len();
                        guard.retain(|_, p| now.duration_since(p.last_seen) <= PEER_TTL);
                        guard.len() != before
                    };
                    if removed {
                        on_change.notify_waiters();
                    }
                }
            }
        }
    });
}

fn upsert_peer(peers: &RwLock<BTreeMap<String, DiscoveredPeer>>, peer: DiscoveredPeer) {
    let mut guard = peers
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    guard.insert(peer.device_id.clone(), peer);
}

fn pick_best_ip<I: IntoIterator<Item = IpAddr>>(addrs: I) -> Option<String> {
    let mut fallback = None;
    for ip in addrs {
        if ip.is_loopback() {
            continue;
        }
        if ip.is_ipv4() {
            return Some(ip.to_string());
        }
        if fallback.is_none() {
            fallback = Some(ip.to_string());
        }
    }
    fallback
}
