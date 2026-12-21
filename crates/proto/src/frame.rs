//! 紧凑二进制帧编解码：`[magic: 2B][version: u16 BE][len: u32 BE][postcard payload]`。
//!
//! 帧头固定 8 字节，避免控制面与未来输入热路径使用 JSON 序列化开销。

use serde::Serialize;
use serde::de::DeserializeOwned;
use thiserror::Error;

use crate::PROTOCOL_MAJOR_VERSION;

/// 帧头魔数（ASCII `SS`）。
pub const FRAME_MAGIC: [u8; 2] = *b"SS";

/// 帧头固定字节数。
pub const FRAME_HEADER_LEN: usize = 8;

/// 单帧最大载荷大小（1 MiB），防止异常或恶意对端触发 OOM。
pub const MAX_FRAME_BYTES: usize = 1 << 20;

/// 帧编解码错误。
#[derive(Debug, Error, PartialEq, Eq)]
pub enum FrameError {
    /// 魔数不匹配，数据流可能损坏或协议错位。
    #[error("无效帧魔数: {0:02x?}")]
    InvalidMagic([u8; 2]),
    /// 协议主版本与当前端不兼容。
    #[error("协议版本不兼容: 期望 {expected}，收到 {actual}")]
    UnsupportedVersion { expected: u16, actual: u16 },
    /// 载荷长度为 0 或超过 [`MAX_FRAME_BYTES`]。
    #[error("非法帧长度: {0} 字节")]
    InvalidLength(usize),
    /// `postcard` 序列化或反序列化失败。
    #[error("载荷编解码失败: {0}")]
    Codec(String),
}

/// 将任意可序列化载荷编码为带 8 字节帧头的完整二进制帧。
///
/// # Errors
/// 当序列化失败或结果超过 [`MAX_FRAME_BYTES`] 时返回 [`FrameError`]。
pub fn encode_frame<T: Serialize>(payload: &T) -> Result<Vec<u8>, FrameError> {
    let body = postcard::to_allocvec(payload).map_err(|e| FrameError::Codec(e.to_string()))?;
    if body.is_empty() || body.len() > MAX_FRAME_BYTES {
        return Err(FrameError::InvalidLength(body.len()));
    }
    let len = u32::try_from(body.len()).map_err(|_| FrameError::InvalidLength(body.len()))?;
    let mut buf = Vec::with_capacity(FRAME_HEADER_LEN + body.len());
    buf.extend_from_slice(&FRAME_MAGIC);
    buf.extend_from_slice(&PROTOCOL_MAJOR_VERSION.to_be_bytes());
    buf.extend_from_slice(&len.to_be_bytes());
    buf.extend_from_slice(&body);
    Ok(buf)
}

/// 解析并校验 8 字节帧头，返回合法载荷长度（字节）。
///
/// # Errors
/// 魔数错误、协议主版本不匹配或长度越界时返回 [`FrameError`]。
pub fn decode_header(header: [u8; FRAME_HEADER_LEN]) -> Result<usize, FrameError> {
    let magic = [header[0], header[1]];
    if magic != FRAME_MAGIC {
        return Err(FrameError::InvalidMagic(magic));
    }
    let version = u16::from_be_bytes([header[2], header[3]]);
    if version != PROTOCOL_MAJOR_VERSION {
        return Err(FrameError::UnsupportedVersion {
            expected: PROTOCOL_MAJOR_VERSION,
            actual: version,
        });
    }
    let len = u32::from_be_bytes([header[4], header[5], header[6], header[7]]) as usize;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(FrameError::InvalidLength(len));
    }
    Ok(len)
}

/// 使用 `postcard` 解码帧体载荷。
///
/// # Errors
/// 反序列化失败时返回 [`FrameError::Codec`]。
pub fn decode_payload<T: DeserializeOwned>(body: &[u8]) -> Result<T, FrameError> {
    postcard::from_bytes(body).map_err(|e| FrameError::Codec(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClusterSyncPayload, ControlMessage, DisplayInfo, MemberInfo};

    #[test]
    fn control_message_round_trip() {
        let msg = ControlMessage::Hello {
            device_id: "dev-1".to_owned(),
            name: "MacBook".to_owned(),
            os: "macos".to_owned(),
            protocol_version: PROTOCOL_MAJOR_VERSION,
            fingerprint: "deadbeef".to_owned(),
            port: 17890,
            displays: vec![DisplayInfo::default_primary()],
        };
        let bytes = encode_frame(&msg).expect("encode hello");
        let hdr: [u8; FRAME_HEADER_LEN] = bytes[..FRAME_HEADER_LEN].try_into().expect("header");
        let len = decode_header(hdr).expect("decode header");
        assert_eq!(len, bytes.len() - FRAME_HEADER_LEN);
        let decoded: ControlMessage =
            decode_payload(&bytes[FRAME_HEADER_LEN..]).expect("decode payload");
        assert_eq!(decoded, msg);
    }

    #[test]
    fn cluster_sync_round_trip() {
        let msg = ControlMessage::ClusterSync(ClusterSyncPayload {
            controller_id: "a".to_owned(),
            epoch: 3,
            focus_id: "b".to_owned(),
            members: vec![MemberInfo {
                device_id: "a".to_owned(),
                name: "A".to_owned(),
                os: "macos".to_owned(),
                online: true,
                fingerprint: "fp-a".to_owned(),
                displays: vec![DisplayInfo::default_primary()],
            }],
        });
        let bytes = encode_frame(&msg).expect("encode sync");
        let decoded: ControlMessage =
            decode_payload(&bytes[FRAME_HEADER_LEN..]).expect("decode sync");
        assert_eq!(decoded, msg);
    }

    #[test]
    fn decode_header_rejects_bad_magic_version_and_length() {
        assert_eq!(
            decode_header(*b"XX\x00\x01\x00\x00\x00\x04"),
            Err(FrameError::InvalidMagic(*b"XX"))
        );
        assert_eq!(
            decode_header(*b"SS\x00\x09\x00\x00\x00\x04"),
            Err(FrameError::UnsupportedVersion {
                expected: PROTOCOL_MAJOR_VERSION,
                actual: 9
            })
        );
        assert_eq!(
            decode_header(*b"SS\x00\x01\x00\x00\x00\x00"),
            Err(FrameError::InvalidLength(0))
        );
        let oversized = ((MAX_FRAME_BYTES + 1) as u32).to_be_bytes();
        let mut hdr = [b'S', b'S', 0, 1, 0, 0, 0, 0];
        hdr[4..8].copy_from_slice(&oversized);
        assert_eq!(
            decode_header(hdr),
            Err(FrameError::InvalidLength(MAX_FRAME_BYTES + 1))
        );
    }
}
