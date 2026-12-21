//! 屏幕布局与输入捕获相关命令。

use std::collections::BTreeMap;
use std::sync::Arc;

use sharescreen_node::Node;
use sharescreen_proto::{DisplayInfo, Side};
use tauri::{AppHandle, Emitter, State};

use crate::error::UiError;

/// 获取本机显示器几何信息列表（主显示器优先）。
#[tauri::command]
pub fn get_displays(node: State<'_, Arc<Node>>) -> Vec<DisplayInfo> {
    node.displays()
}

/// 获取当前屏幕邻接布局快照。
#[tauri::command]
pub fn get_layout(node: State<'_, Arc<Node>>) -> BTreeMap<String, BTreeMap<Side, String>> {
    node.get_layout()
}

/// 设置本机在指定方向的邻居设备并同步到集群。
///
/// # Errors
/// 邻居 ID 无效、指向本机或持久化失败时返回 [`UiError`]。
#[tauri::command]
pub fn set_layout_neighbor(
    app: AppHandle,
    node: State<'_, Arc<Node>>,
    neighbor_id: String,
    side: Side,
) -> Result<(), UiError> {
    node.set_layout_neighbor(&neighbor_id, side)?;
    let _ = app.emit("cluster:changed", ());
    Ok(())
}

/// 清空全部布局邻接关系并同步到集群。
#[tauri::command]
pub fn clear_layout(app: AppHandle, node: State<'_, Arc<Node>>) {
    node.clear_layout();
    let _ = app.emit("cluster:changed", ());
}

/// 启用本机键鼠捕获（未授权时触发系统权限引导并返回错误提示）。
///
/// # Errors
/// 缺少系统权限或平台暂不支持时返回 [`UiError`]。
#[tauri::command]
pub fn enable_input_capture(app: AppHandle, node: State<'_, Arc<Node>>) -> Result<(), UiError> {
    node.enable_input_capture()?;
    let _ = app.emit("cluster:changed", ());
    Ok(())
}

/// 停用本机键鼠捕获并恢复光标和焦点到本机。
#[tauri::command]
pub fn disable_input_capture(app: AppHandle, node: State<'_, Arc<Node>>) {
    node.disable_input_capture();
    let _ = app.emit("cluster:changed", ());
}

/// 主动弹出系统权限设置页（例如 macOS 辅助功能）。
#[tauri::command]
pub fn prompt_input_permission(node: State<'_, Arc<Node>>) {
    node.prompt_input_permission();
}
