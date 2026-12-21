//! 集群状态、设备列表、配对与连接命令。

use std::sync::Arc;

use sharescreen_node::Node;
use sharescreen_proto::{ClusterSnapshot, DeviceSummary};
use tauri::State;

use crate::error::UiError;

/// 获取当前集群主控、焦点、世代、配对码与权限快照。
#[tauri::command]
pub fn get_cluster_status(node: State<'_, Arc<Node>>) -> ClusterSnapshot {
    node.cluster_status()
}

/// 获取设备列表快照（合并本机、局域网发现、已信任与已连接状态）。
#[tauri::command]
pub fn list_devices(node: State<'_, Arc<Node>>) -> Vec<DeviceSummary> {
    node.list_devices()
}

/// 生成本机 6 位配对码并开放 60 秒配对窗口。
#[tauri::command]
pub fn begin_pairing(node: State<'_, Arc<Node>>) -> ClusterSnapshot {
    node.begin_pairing()
}

/// 立即关闭本机配对窗口。
#[tauri::command]
pub fn cancel_pairing(node: State<'_, Arc<Node>>) -> ClusterSnapshot {
    node.cancel_pairing()
}

/// 输入对方展示的配对码发起 QUIC 配对连接。
///
/// # Errors
/// 未发现设备、配对码错误或 QUIC 连接失败时返回 [`UiError`]。
#[tauri::command]
pub async fn pair_with_device(
    node: State<'_, Arc<Node>>,
    device_id: String,
    code: String,
) -> Result<(), UiError> {
    node.pair_with_device(&device_id, &code)
        .await
        .map_err(UiError::from)
}

/// 手动输入 IP / Tailscale MagicDNS 主机名与端口直连配对。
///
/// # Errors
/// 地址无效、配对码错误或 QUIC 连接失败时返回 [`UiError`]。
#[tauri::command]
pub async fn pair_direct(
    node: State<'_, Arc<Node>>,
    host: String,
    port: u16,
    code: String,
) -> Result<String, UiError> {
    node.pair_direct(&host, port, &code)
        .await
        .map_err(UiError::from)
}

/// 连接已配对信任的在线设备。
///
/// # Errors
/// 设备离线、未配对或拨号失败时返回 [`UiError`]。
#[tauri::command]
pub async fn connect_device(node: State<'_, Arc<Node>>, device_id: String) -> Result<(), UiError> {
    node.connect_device(&device_id).await.map_err(UiError::from)
}

/// 夺取输入主控权（热切换）。
///
/// # Errors
/// 启用捕获失败时返回 [`UiError`]。
#[tauri::command]
pub fn claim_controller(node: State<'_, Arc<Node>>) -> Result<ClusterSnapshot, UiError> {
    node.claim_controller().map_err(UiError::from)
}

/// 将输入主控权主动移交给指定在线设备。
///
/// # Errors
/// 当前非主控或目标设备不在线时返回 [`UiError`]。
#[tauri::command]
pub fn handoff_controller(
    node: State<'_, Arc<Node>>,
    target_id: String,
) -> Result<ClusterSnapshot, UiError> {
    node.handoff_controller(&target_id).map_err(UiError::from)
}
