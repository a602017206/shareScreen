//! 局域网发现、设备证书身份与 QUIC + mTLS 会话层。
//!
//! 模块边界：
//! - [`identity`]：设备 UUID、自签 X.509 证书、SHA-256 指纹与已信任对端持久化，以及 mTLS 配置构造。
//! - [`discovery`]：mDNS-SD（`_sharescreen._udp.local.`）与 UDP 广播兜底发现。
//! - [`session`]：QUIC 监听/拨号、控制流握手、6 位配对码校验、集群状态同步与 3 次心跳超时判离线。

pub mod discovery;
pub mod identity;
pub mod session;

use sharescreen_proto::frame::FrameError;
use thiserror::Error;

/// 网络层统一错误类型。
#[derive(Debug, Error)]
pub enum NetError {
    /// 文件或网络 I/O 失败。
    #[error("I/O 错误: {0}")]
    Io(#[from] std::io::Error),
    /// 持久化 JSON 编解码失败。
    #[error("JSON 错误: {0}")]
    Json(#[from] serde_json::Error),
    /// 协议帧编解码或版本校验失败。
    #[error("协议帧错误: {0}")]
    Frame(#[from] FrameError),
    /// TLS / 证书配置或握手错误。
    #[error("TLS 错误: {0}")]
    Tls(String),
    /// QUIC 连接或流操作错误。
    #[error("QUIC 错误: {0}")]
    Quic(String),
    /// 配对、认证或协议语义拒绝。
    #[error("{0}")]
    Protocol(String),
}
