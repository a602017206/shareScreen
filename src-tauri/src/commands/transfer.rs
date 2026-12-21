//! 跨机文件传输、落盘目录与冲突策略命令。

use std::sync::Arc;

use serde::Serialize;
use sharescreen_node::Node;
use sharescreen_proto::transfer::{ConflictPolicy, TransferProgress};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_dialog::DialogExt;

use crate::error::UiError;

/// 文件传输配置快照。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferSettings {
    /// 当前生效的落盘目录。
    pub download_dir: String,
    /// 同名文件冲突策略。
    pub conflict_policy: ConflictPolicy,
}

/// 打开系统原生多文件选择框，返回选中的文件路径列表。
#[tauri::command]
pub async fn pick_files_for_transfer(app: AppHandle) -> Vec<String> {
    let picked = app.dialog().file().blocking_pick_files();
    picked
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.into_path().ok())
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

/// 打开系统目录选择框并更新文件落盘目录。
///
/// # Errors
/// 写入配置文件失败时返回 [`UiError`]。
#[tauri::command]
pub async fn pick_download_dir(
    app: AppHandle,
    node: State<'_, Arc<Node>>,
) -> Result<Option<String>, UiError> {
    let Some(folder) = app.dialog().file().blocking_pick_folder() else {
        return Ok(None);
    };
    let Ok(path) = folder.into_path() else {
        return Ok(None);
    };
    let saved = node.set_download_dir(&path.to_string_lossy())?;
    let _ = app.emit("cluster:changed", ());
    Ok(Some(saved))
}

/// 向指定已连接设备发起跨机文件传输。
///
/// # Errors
/// 文件列表为空或路径无效时返回 [`UiError`]。
#[tauri::command]
pub async fn send_files_to_device(
    app: AppHandle,
    node: State<'_, Arc<Node>>,
    device_id: String,
    paths: Vec<String>,
) -> Result<usize, UiError> {
    let count = node.send_files_to_device(&device_id, paths)?;
    let _ = app.emit("cluster:changed", ());
    Ok(count)
}

/// 查询当前全部传输任务进度列表。
#[tauri::command]
pub fn list_transfers(node: State<'_, Arc<Node>>) -> Vec<TransferProgress> {
    node.list_transfers()
}

/// 获取当前文件传输配置（生效落盘目录与冲突策略）。
#[tauri::command]
pub fn get_transfer_settings(node: State<'_, Arc<Node>>) -> TransferSettings {
    TransferSettings {
        download_dir: node.effective_download_dir().to_string_lossy().into_owned(),
        conflict_policy: node.conflict_policy(),
    }
}

/// 更新并持久化同名文件冲突策略。
///
/// # Errors
/// 写入配置失败时返回 [`UiError`]。
#[tauri::command]
pub fn set_conflict_policy(
    app: AppHandle,
    node: State<'_, Arc<Node>>,
    policy: ConflictPolicy,
) -> Result<ConflictPolicy, UiError> {
    let saved = node.set_conflict_policy(policy)?;
    let _ = app.emit("cluster:changed", ());
    Ok(saved)
}

/// 在系统文件管理器中显示已完成传输的文件。
///
/// # Errors
/// 找不到对应已完成记录时返回 [`UiError`]。
#[tauri::command]
pub fn reveal_transfer_file(
    node: State<'_, Arc<Node>>,
    transfer_id: String,
) -> Result<(), UiError> {
    node.reveal_transfer_file(&transfer_id)
        .map_err(UiError::from)
}
