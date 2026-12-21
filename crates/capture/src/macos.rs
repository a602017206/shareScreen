use std::io::Write;
use std::process::{Command, Stdio};

use core_graphics::display::{CGDisplay, CGMainDisplayID};
use sharescreen_proto::DisplayInfo;

use crate::{CaptureError, CapturedFrame, bgra_to_rgba_rows};

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

pub fn has_screen_capture_permission() -> bool {
    // SAFETY: CoreGraphics 无参数权限查询 API，线程安全。
    unsafe { CGPreflightScreenCaptureAccess() }
}

pub fn request_screen_capture_permission() -> bool {
    // SAFETY: CoreGraphics 系统授权提示 API，无指针参数。
    unsafe { CGRequestScreenCaptureAccess() }
}

pub fn capture_display(display: &DisplayInfo) -> Result<CapturedFrame, CaptureError> {
    if !has_screen_capture_permission() {
        let _ = request_screen_capture_permission();
        return Err(CaptureError::PermissionDenied);
    }

    let id = if display.id == 0 {
        // SAFETY: `CGMainDisplayID` 返回主显示器 ID，无前置条件。
        unsafe { CGMainDisplayID() }
    } else {
        display.id
    };

    let image = CGDisplay::new(id)
        .image()
        .ok_or_else(|| CaptureError::Failed("无法获取 macOS 屏幕图像".to_owned()))?;
    let width = image.width();
    let height = image.height();
    let bytes_per_row = image.bytes_per_row();
    let data = image.data();
    let raw = data.bytes();

    if width == 0 || height == 0 || raw.len() < height * bytes_per_row {
        return Err(CaptureError::Failed("屏幕图像数据不完整".to_owned()));
    }

    let rgba = bgra_to_rgba_rows(raw, width, height, bytes_per_row);
    Ok(CapturedFrame {
        width: u32::try_from(width).unwrap_or(u32::MAX),
        height: u32::try_from(height).unwrap_or(u32::MAX),
        rgba,
    })
}

pub fn read_clipboard_text() -> Option<String> {
    let out = Command::new("pbpaste").output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

pub fn write_clipboard_text(text: &str) -> Result<(), CaptureError> {
    let mut child = Command::new("pbcopy")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| CaptureError::Failed(format!("启动 pbcopy 失败: {e}")))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|e| CaptureError::Failed(format!("写入 pbcopy 失败: {e}")))?;
    }
    let status = child
        .wait()
        .map_err(|e| CaptureError::Failed(format!("等待 pbcopy 失败: {e}")))?;
    if !status.success() {
        return Err(CaptureError::Failed("pbcopy 退出异常".to_owned()));
    }
    Ok(())
}
