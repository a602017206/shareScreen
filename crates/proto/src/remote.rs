//! 远程桌面视频帧、输入映射与自适应码率契约。

use serde::{Deserialize, Serialize};

use crate::DisplayInfo;
use crate::frame::FrameError;
use crate::input::{LogicalKey, MouseButton};

/// 远程桌面单帧最大载荷（4 MiB）。
pub const MAX_REMOTE_FRAME_BYTES: usize = 4 << 20;

/// 远程桌面视频编码格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum RemoteCodec {
    /// 自适应质量与分辨率的 JPEG 帧（纯 Rust 跨平台零系统依赖）。
    Jpeg = 1,
}

/// 远程桌面二进制帧载荷（经 `StreamKind::RemoteDesktop` 传输）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteFrame {
    /// 递增帧序号。
    pub seq: u64,
    /// 目标显示器 ID。
    pub display_id: u32,
    /// 编码后图像宽度（像素）。
    pub width: u16,
    /// 编码后图像高度（像素）。
    pub height: u16,
    /// 被控端原始显示器逻辑宽度。
    pub src_width: u32,
    /// 被控端原始显示器逻辑高度。
    pub src_height: u32,
    /// 编码格式。
    pub codec: RemoteCodec,
    /// 当前编码质量（10..=95）。
    pub quality: u8,
    /// 发送时间戳（毫秒）。
    pub timestamp_ms: u64,
    /// 编码后的图像字节。
    pub data: Vec<u8>,
}

/// 编码远程桌面帧为 `[len: u32 BE][postcard payload]`。
///
/// # Errors
/// 序列化失败或超过 [`MAX_REMOTE_FRAME_BYTES`] 时返回 [`FrameError`]。
pub fn encode_remote_frame(frame: &RemoteFrame) -> Result<Vec<u8>, FrameError> {
    let body = postcard::to_allocvec(frame).map_err(|e| FrameError::Codec(e.to_string()))?;
    if body.is_empty() || body.len() > MAX_REMOTE_FRAME_BYTES {
        return Err(FrameError::InvalidLength(body.len()));
    }
    let len = u32::try_from(body.len()).map_err(|_| FrameError::InvalidLength(body.len()))?;
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

/// 解码远程桌面帧载荷。
///
/// # Errors
/// 反序列化失败时返回 [`FrameError::Codec`]。
pub fn decode_remote_frame(body: &[u8]) -> Result<RemoteFrame, FrameError> {
    postcard::from_bytes(body).map_err(|e| FrameError::Codec(e.to_string()))
}

/// 远程桌面窗口回传给被控端的绝对坐标输入事件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RemoteInputEvent {
    /// 绝对坐标移动（`norm_x_milli` / `norm_y_milli` 范围 `0..=10000`）。
    MoveAbs {
        display_id: u32,
        norm_x_milli: u16,
        norm_y_milli: u16,
    },
    /// 指定位置鼠标按键按下或抬起。
    Button {
        display_id: u32,
        norm_x_milli: u16,
        norm_y_milli: u16,
        button: MouseButton,
        down: bool,
    },
    /// 滚轮滚动。
    Wheel { delta_x: i32, delta_y: i32 },
    /// 键盘按键按下或抬起。
    Key { code: LogicalKey, down: bool },
}

/// 远程桌面画质档位（供自适应码率与用户手动选择）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RemoteQualityPreset {
    /// 根据 RTT 与发送耗时自动调节分辨率/帧率/质量。
    #[default]
    Auto,
    /// 高清（1600px 宽，24fps，质量 75）。
    High,
    /// 均衡（1280px 宽，18fps，质量 60）。
    Balanced,
    /// 流畅/弱网（960px 宽，12fps，质量 45，适合 Tailscale DERP 中继）。
    Low,
}

impl RemoteQualityPreset {
    /// 返回 `(max_width, fps, quality)` 参数三元组。
    #[must_use]
    pub const fn params(self) -> (u16, u8, u8) {
        match self {
            Self::Auto | Self::High => (1600, 24, 75),
            Self::Balanced => (1280, 18, 60),
            Self::Low => (960, 12, 45),
        }
    }
}

/// 前端展示的远程桌面实时状态快照。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopStatus {
    /// 当前是否正在观看远程桌面。
    pub active: bool,
    /// 被控端设备 ID。
    pub peer_id: String,
    /// 被控端设备名称。
    pub peer_name: String,
    /// 当前观看的显示器 ID。
    pub display_id: u32,
    /// 被控端可用显示器列表。
    pub displays: Vec<DisplayInfo>,
    /// 当前图像宽度。
    pub width: u16,
    /// 当前图像高度。
    pub height: u16,
    /// 当前目标帧率。
    pub fps: u8,
    /// 当前编码质量。
    pub quality: u8,
    /// 画质档位。
    pub preset: RemoteQualityPreset,
    /// 估算下行码率（kbps）。
    pub kbps: u32,
    /// QUIC 链路往返时延（ms）。
    pub rtt_ms: u32,
    /// 是否启用双向剪贴板同步。
    pub clipboard_sync: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_frame_round_trip() {
        let frame = RemoteFrame {
            seq: 42,
            display_id: 1,
            width: 1280,
            height: 720,
            src_width: 2560,
            src_height: 1440,
            codec: RemoteCodec::Jpeg,
            quality: 75,
            timestamp_ms: 1_700_000_000_000,
            data: vec![0xFF, 0xD8, 0xFF, 0xD9],
        };
        let encoded = encode_remote_frame(&frame).expect("encode remote frame");
        let len = u32::from_be_bytes([encoded[0], encoded[1], encoded[2], encoded[3]]) as usize;
        assert_eq!(len, encoded.len() - 4);
        let decoded = decode_remote_frame(&encoded[4..]).expect("decode remote frame");
        assert_eq!(decoded, frame);
    }
}
