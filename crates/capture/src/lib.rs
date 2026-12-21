//! 跨平台屏幕采集、JPEG 自适应编码与剪贴板文本同步适配器。
//!
//! - macOS：通过 `CoreGraphics` 采集指定显示器图像，`pbcopy`/`pbpaste` 读写剪贴板。
//! - Windows：通过 GDI `BitBlt` + `GetDIBits` 采集虚拟桌面指定区域，`Win32` 剪贴板 API 读写文本。
//! - Linux / 其他平台：提供可测试的合成帧桩实现，保障工作区编译与单测通过。

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, RgbaImage};
use sharescreen_proto::DisplayInfo;
use thiserror::Error;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod stub;
#[cfg(target_os = "windows")]
mod windows;

/// 屏幕采集与编码错误。
#[derive(Debug, Error)]
pub enum CaptureError {
    /// 缺少系统屏幕录制权限。
    #[error("缺少屏幕录制权限，请在系统设置中授权后重试")]
    PermissionDenied,
    /// 当前平台不支持屏幕采集。
    #[error("当前平台暂不支持屏幕采集: {0}")]
    Unsupported(String),
    /// 系统采集或编码失败。
    #[error("屏幕采集/编码失败: {0}")]
    Failed(String),
}

/// 采集到的原始 RGBA 帧。
#[derive(Debug, Clone)]
pub struct CapturedFrame {
    /// 图像宽度（像素）。
    pub width: u32,
    /// 图像高度（像素）。
    pub height: u32,
    /// 紧密排列的 RGBA8 像素数据（长度 `width * height * 4`）。
    pub rgba: Vec<u8>,
}

/// 编码后的 JPEG 帧及采样哈希（用于静止画面跳过）。
#[derive(Debug, Clone)]
pub struct EncodedFrame {
    /// 编码后宽度。
    pub width: u16,
    /// 编码后高度。
    pub height: u16,
    /// 原始显示器逻辑宽度。
    pub src_width: u32,
    /// 原始显示器逻辑高度。
    pub src_height: u32,
    /// JPEG 字节流。
    pub jpeg: Vec<u8>,
    /// 采样像素哈希。
    pub hash: u64,
}

/// 检查当前进程是否已具备屏幕录制权限。
#[must_use]
pub fn has_screen_capture_permission() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::has_screen_capture_permission()
    }
    #[cfg(target_os = "windows")]
    {
        true
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        true
    }
}

/// 请求系统屏幕录制权限（macOS 将弹出系统授权提示）。
#[must_use]
pub fn request_screen_capture_permission() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::request_screen_capture_permission()
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

/// 采集指定显示器的当前画面。
///
/// # Errors
/// 权限不足或系统抓屏失败时返回 [`CaptureError`]。
pub fn capture_display(display: &DisplayInfo) -> Result<CapturedFrame, CaptureError> {
    #[cfg(target_os = "macos")]
    {
        macos::capture_display(display)
    }
    #[cfg(target_os = "windows")]
    {
        windows::capture_display(display)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        stub::capture_display(display)
    }
}

/// 计算快速采样 FNV-1a 64 位哈希，用于检测画面是否静止以节省带宽。
#[must_use]
pub fn sample_frame_hash(rgba: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let step = (rgba.len() / 2048).max(4);
    for chunk in rgba.chunks(step) {
        for &b in chunk.iter().take(4) {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

/// 将原始 RGBA 帧按 `max_width` 与 `quality` 缩放并编码为 JPEG。
///
/// # Errors
/// 图像尺寸非法或 JPEG 编码失败时返回 [`CaptureError::Failed`]。
pub fn encode_jpeg(
    frame: &CapturedFrame,
    display: &DisplayInfo,
    max_width: u16,
    quality: u8,
) -> Result<EncodedFrame, CaptureError> {
    let img = RgbaImage::from_raw(frame.width, frame.height, frame.rgba.clone())
        .ok_or_else(|| CaptureError::Failed("RGBA 缓冲区尺寸不匹配".to_owned()))?;
    let dyn_img = DynamicImage::ImageRgba8(img);

    let max_w = u32::from(max_width.max(320));
    let scaled = if frame.width > max_w {
        let new_h =
            ((u64::from(frame.height) * u64::from(max_w)) / u64::from(frame.width)).max(1) as u32;
        dyn_img.resize_exact(max_w, new_h, FilterType::Triangle)
    } else {
        dyn_img
    };

    let rgb = scaled.to_rgb8();
    let out_w = u16::try_from(rgb.width())
        .map_err(|_| CaptureError::Failed("输出宽度超出 u16 范围".to_owned()))?;
    let out_h = u16::try_from(rgb.height())
        .map_err(|_| CaptureError::Failed("输出高度超出 u16 范围".to_owned()))?;
    let hash = sample_frame_hash(rgb.as_raw());

    let mut jpeg = Vec::with_capacity(64 * 1024);
    let mut encoder = JpegEncoder::new_with_quality(&mut jpeg, quality.clamp(10, 95));
    encoder
        .encode_image(&rgb)
        .map_err(|e| CaptureError::Failed(format!("JPEG 编码失败: {e}")))?;

    Ok(EncodedFrame {
        width: out_w,
        height: out_h,
        src_width: display.width.max(1),
        src_height: display.height.max(1),
        jpeg,
        hash,
    })
}

/// 读取本机系统剪贴板中的纯文本（无文本或读取失败时返回 `None`）。
#[must_use]
pub fn read_clipboard_text() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        macos::read_clipboard_text()
    }
    #[cfg(target_os = "windows")]
    {
        windows::read_clipboard_text()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        stub::read_clipboard_text()
    }
}

/// 将纯文本写入本机系统剪贴板。
///
/// # Errors
/// 打开或写入系统剪贴板失败时返回 [`CaptureError::Failed`]。
pub fn write_clipboard_text(text: &str) -> Result<(), CaptureError> {
    #[cfg(target_os = "macos")]
    {
        macos::write_clipboard_text(text)
    }
    #[cfg(target_os = "windows")]
    {
        windows::write_clipboard_text(text)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        stub::write_clipboard_text(text)
    }
}

/// 将 4 字节 BGRA 缓冲就地转换为 RGBA（用于 macOS/Windows 原生帧缓冲）。
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) fn bgra_to_rgba_rows(
    src: &[u8],
    width: usize,
    height: usize,
    bytes_per_row: usize,
) -> Vec<u8> {
    let mut out = vec![0u8; width * height * 4];
    for y in 0..height {
        let src_row = &src[y * bytes_per_row..y * bytes_per_row + width * 4];
        let dst_row = &mut out[y * width * 4..(y + 1) * width * 4];
        for (s, d) in src_row
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst_row.as_chunks_mut::<4>().0.iter_mut())
        {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = 255;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_jpeg_scales_and_produces_valid_jpeg() {
        let display = DisplayInfo {
            id: 0,
            width: 1920,
            height: 1080,
            origin_x: 0,
            origin_y: 0,
            scale_factor_milli: 1000,
            primary: true,
        };
        let frame = CapturedFrame {
            width: 1920,
            height: 1080,
            rgba: vec![128u8; 1920 * 1080 * 4],
        };
        let encoded = encode_jpeg(&frame, &display, 960, 60).expect("encode jpeg");
        assert_eq!(encoded.width, 960);
        assert_eq!(encoded.height, 540);
        assert!(encoded.jpeg.starts_with(&[0xFF, 0xD8]));
        assert!(encoded.jpeg.ends_with(&[0xFF, 0xD9]));
    }
}
