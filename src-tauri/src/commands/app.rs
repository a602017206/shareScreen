//! 应用基础信息、平台状态与界面语言命令。

use std::fs;
use std::sync::Arc;

use sharescreen_node::Node;
use sharescreen_proto::{AppInfo, FocusSwitchPolicy, PlatformStatus};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

use crate::error::UiError;

/// 获取应用名称、版本、平台与当前语言。
#[tauri::command]
pub fn get_app_info(node: State<'_, Arc<Node>>) -> AppInfo {
    node.app_info()
}

/// 获取当前操作系统的支持态势摘要。
#[tauri::command]
pub fn get_platform_status(node: State<'_, Arc<Node>>) -> PlatformStatus {
    node.platform_status()
}

/// 获取已保存的界面语言（默认 `zh-CN`）。
#[tauri::command]
pub fn get_locale(node: State<'_, Arc<Node>>) -> String {
    node.locale()
}

/// 切换并持久化界面语言，成功后广播 `cluster:changed` 供界面同步刷新。
///
/// # Errors
/// 写入本地配置失败时返回 [`UiError`]。
#[tauri::command]
pub fn set_locale(
    app: AppHandle,
    node: State<'_, Arc<Node>>,
    locale: String,
) -> Result<String, UiError> {
    let saved = node.set_locale(&locale)?;
    let _ = app.emit("cluster:changed", ());
    Ok(saved)
}

/// 设置并持久化主控热切换时的焦点策略（`KeepFocus` / `ReturnHome`）。
///
/// # Errors
/// 写入本地配置失败时返回 [`UiError`]。
#[tauri::command]
pub fn set_focus_policy(
    app: AppHandle,
    node: State<'_, Arc<Node>>,
    policy: FocusSwitchPolicy,
) -> Result<FocusSwitchPolicy, UiError> {
    let saved = node.set_focus_policy(policy)?;
    let _ = app.emit("cluster:changed", ());
    Ok(saved)
}

/// 设置并持久化全局夺取主控热键，同时尝试重新注册系统全局快捷键。
///
/// # Errors
/// 热键格式无效或写入配置失败时返回 [`UiError`]。
#[tauri::command]
pub fn set_claim_hotkey(
    app: AppHandle,
    node: State<'_, Arc<Node>>,
    hotkey: String,
) -> Result<String, UiError> {
    crate::register_claim_shortcut(&app, &hotkey).map_err(|msg| UiError {
        code: "INVALID_ARGUMENT",
        message: msg,
    })?;
    let saved = node.set_claim_hotkey(&hotkey)?;
    let _ = app.emit("cluster:changed", ());
    Ok(saved)
}

/// 选择保存路径并导出脱敏后的运行诊断包（JSON）。
///
/// # Errors
/// 写入诊断文件失败时返回 [`UiError`]。
#[tauri::command]
pub async fn export_diagnostics(
    app: AppHandle,
    node: State<'_, Arc<Node>>,
) -> Result<Option<String>, UiError> {
    let Some(file_path) = app
        .dialog()
        .file()
        .set_file_name("sharescreen-diagnostics.json")
        .add_filter("JSON", &["json"])
        .blocking_save_file()
    else {
        return Ok(None);
    };
    let Ok(dest) = file_path.into_path() else {
        return Ok(None);
    };

    let log_tail = app
        .path()
        .app_log_dir()
        .ok()
        .map(|dir| dir.join("sharescreen.log"))
        .and_then(|p| fs::read_to_string(p).ok())
        .map(|content| {
            let lines: Vec<&str> = content.lines().rev().take(200).collect();
            lines.into_iter().rev().collect::<Vec<_>>().join("\n")
        });

    node.export_diagnostics(&dest, log_tail)?;
    Ok(Some(dest.to_string_lossy().into_owned()))
}
