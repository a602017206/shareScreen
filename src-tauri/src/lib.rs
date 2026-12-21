//! shareScreen Tauri v2 桌面壳。
//!
//! 职责边界：仅承载窗口、系统托盘、单实例保护、全局热键与 IPC 命令桥接；
//! 全部业务状态与平台能力均委托给 `sharescreen-node`。

mod commands;
mod error;
mod tray;

use sharescreen_node::Node;
use tauri::{AppHandle, Emitter, Manager, WindowEvent};
use tracing::{error, info, warn};

/// 注册或更新全局夺取主控快捷键（桌面平台有效）。
///
/// # Errors
/// 快捷键表达式无效或被系统/其他应用占用时返回可读错误说明。
pub fn register_claim_shortcut(app: &AppHandle, hotkey: &str) -> Result<(), String> {
    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    {
        use std::sync::Arc;
        use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

        let gs = app.global_shortcut();
        let _ = gs.unregister_all();
        let node = app.state::<Arc<Node>>().inner().clone();
        gs.on_shortcut(hotkey, move |app_handle, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                if let Err(err) = node.claim_controller() {
                    warn!(error = %err, "全局热键夺取主控失败");
                }
                let _ = app_handle.emit("cluster:changed", ());
            }
        })
        .map_err(|err| format!("注册全局热键「{hotkey}」失败: {err}"))?;
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        let _ = (app, hotkey);
    }
    Ok(())
}

/// 启动桌面应用并进入 Tauri 事件循环。
pub fn run() {
    init_tracing();

    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            tray::show_main_window(app);
        }));

    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    {
        builder = builder.plugin(tauri_plugin_global_shortcut::Builder::new().build());
    }

    let builder = builder
        .setup(|app| {
            let config_dir = app.path().app_config_dir().ok();
            let node = tauri::async_runtime::block_on(async { Node::start(config_dir) })
                .map_err(|err| -> Box<dyn std::error::Error> { Box::new(err) })?;
            app.manage(node.clone());

            let frame_handle = app.handle().clone();
            node.set_remote_frame_handler(std::sync::Arc::new(move |frame| {
                let _ = frame_handle.emit("remote:frame", frame);
            }));

            let hotkey = node.cluster_status().claim_hotkey;
            if let Err(err) = register_claim_shortcut(app.handle(), &hotkey) {
                warn!(error = %err, "初始注册全局热键失败，可稍后在设置页调整");
            }

            let status_item = tray::setup_tray(app.handle(), node.clone())?;
            let app_handle = app.handle().clone();
            let watch_node = node.clone();
            let notify = node.on_change();
            tauri::async_runtime::spawn(async move {
                loop {
                    notify.notified().await;
                    let _ = status_item.set_text(watch_node.tray_status_label());
                    let _ = app_handle.emit("cluster:changed", ());
                }
            });

            info!(
                version = env!("CARGO_PKG_VERSION"),
                port = node.cluster_status().port,
                "shareScreen 桌面壳已启动"
            );
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                // 关窗默认隐藏到托盘常驻，真正退出通过托盘菜单「退出」触发。
                api.prevent_close();
                if let Err(err) = window.hide() {
                    error!(error = %err, "隐藏主窗口失败");
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::app::get_app_info,
            commands::app::get_platform_status,
            commands::app::get_locale,
            commands::app::set_locale,
            commands::app::set_focus_policy,
            commands::app::set_claim_hotkey,
            commands::app::export_diagnostics,
            commands::cluster::get_cluster_status,
            commands::cluster::list_devices,
            commands::cluster::begin_pairing,
            commands::cluster::cancel_pairing,
            commands::cluster::pair_with_device,
            commands::cluster::pair_direct,
            commands::cluster::connect_device,
            commands::cluster::claim_controller,
            commands::cluster::handoff_controller,
            commands::layout::get_displays,
            commands::layout::get_layout,
            commands::layout::set_layout_neighbor,
            commands::layout::clear_layout,
            commands::layout::enable_input_capture,
            commands::layout::disable_input_capture,
            commands::layout::prompt_input_permission,
            commands::transfer::pick_files_for_transfer,
            commands::transfer::pick_download_dir,
            commands::transfer::send_files_to_device,
            commands::transfer::list_transfers,
            commands::transfer::get_transfer_settings,
            commands::transfer::set_conflict_policy,
            commands::transfer::reveal_transfer_file,
            commands::remote::get_remote_status,
            commands::remote::start_remote_desktop,
            commands::remote::adjust_remote_desktop,
            commands::remote::stop_remote_desktop,
            commands::remote::send_remote_input,
            commands::remote::set_clipboard_sync,
            commands::remote::has_screen_capture_permission,
            commands::remote::request_screen_capture_permission,
        ]);

    if let Err(err) = builder.run(tauri::generate_context!()) {
        error!(error = %err, "运行 Tauri 应用失败");
        std::process::exit(1);
    }
}

fn init_tracing() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}
