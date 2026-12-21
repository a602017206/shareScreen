//! 系统托盘菜单与主窗口唤醒逻辑。

use std::sync::Arc;

use sharescreen_node::Node;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Runtime};

const MENU_STATUS: &str = "tray_status";
const MENU_SHOW: &str = "tray_show";
const MENU_QUIT: &str = "tray_quit";

/// 初始化系统托盘：展示当前主控/焦点状态，提供「显示主窗口」与「退出」。
///
/// 返回状态菜单项句柄，供后台状态变更时动态刷新文本。
///
/// # Errors
/// 托盘菜单或图标创建失败时返回 Tauri 错误。
pub fn setup_tray<R: Runtime>(app: &AppHandle<R>, node: Arc<Node>) -> tauri::Result<MenuItem<R>> {
    let status_item = MenuItem::with_id(
        app,
        MENU_STATUS,
        node.tray_status_label(),
        false,
        None::<&str>,
    )?;
    let show_item = MenuItem::with_id(app, MENU_SHOW, "显示主窗口", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, MENU_QUIT, "退出", true, None::<&str>)?;

    let menu = Menu::with_items(app, &[&status_item, &sep, &show_item, &quit_item])?;

    let mut builder = TrayIconBuilder::with_id("main-tray")
        .menu(&menu)
        .tooltip("局域网键鼠共享")
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            MENU_SHOW => show_main_window(app),
            MENU_QUIT => {
                node.stop();
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    builder.build(app)?;
    Ok(status_item)
}

/// 显示并聚焦主窗口（用于托盘点击或单实例二次启动唤醒）。
pub fn show_main_window<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}
