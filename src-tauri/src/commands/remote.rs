//! 远程桌面推流控制、键鼠事件回传、剪贴板同步与屏幕录制权限命令。

use std::sync::Arc;

use sharescreen_node::Node;
use sharescreen_proto::remote::{RemoteDesktopStatus, RemoteInputEvent, RemoteQualityPreset};
use tauri::State;

use crate::error::UiError;

/// 获取当前远程桌面会话状态快照。
#[tauri::command]
pub fn get_remote_status(node: State<'_, Arc<Node>>) -> RemoteDesktopStatus {
    node.remote_status()
}

/// 请求观看指定在线设备的远程桌面。
///
/// # Errors
/// 目标设备不在线或发送开启信令失败时返回 [`UiError`]。
#[tauri::command]
pub async fn start_remote_desktop(
    node: State<'_, Arc<Node>>,
    peer_id: String,
    display_id: Option<u32>,
    preset: RemoteQualityPreset,
) -> Result<RemoteDesktopStatus, UiError> {
    node.start_remote_desktop(&peer_id, display_id, preset)
        .map_err(UiError::from)
}

/// 动态调整远程桌面显示器或画质档位。
///
/// # Errors
/// 当前未在观看远程桌面或调整失败时返回 [`UiError`]。
#[tauri::command]
pub fn adjust_remote_desktop(
    node: State<'_, Arc<Node>>,
    display_id: Option<u32>,
    preset: Option<RemoteQualityPreset>,
) -> Result<RemoteDesktopStatus, UiError> {
    node.adjust_remote_desktop(display_id, preset)
        .map_err(UiError::from)
}

/// 停止远程桌面观看会话。
#[tauri::command]
pub fn stop_remote_desktop(node: State<'_, Arc<Node>>) -> RemoteDesktopStatus {
    node.stop_remote_desktop()
}

/// 回传远程桌面窗口内的鼠标/键盘事件。
///
/// # Errors
/// 远程桌面未连接或回传失败时返回 [`UiError`]。
#[tauri::command]
pub fn send_remote_input(
    node: State<'_, Arc<Node>>,
    event: RemoteInputEvent,
) -> Result<(), UiError> {
    node.send_remote_input(event).map_err(UiError::from)
}

/// 切换跨机双向剪贴板文本同步开关。
#[tauri::command]
pub fn set_clipboard_sync(node: State<'_, Arc<Node>>, enabled: bool) -> RemoteDesktopStatus {
    node.set_clipboard_sync(enabled)
}

/// 检查本机是否已获得系统屏幕录制权限（macOS）。
#[tauri::command]
pub fn has_screen_capture_permission(node: State<'_, Arc<Node>>) -> bool {
    node.has_screen_capture_permission()
}

/// 请求本机系统屏幕录制权限（macOS）。
#[tauri::command]
pub fn request_screen_capture_permission(node: State<'_, Arc<Node>>) -> bool {
    node.request_screen_capture_permission()
}
