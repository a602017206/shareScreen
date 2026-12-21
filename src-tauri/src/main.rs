//! shareScreen 桌面端可执行入口。
//!
//! 二进制名称固定为 `sharescreen`，避免与全局共享 `target-dir` 中的其他项目产物冲突。

// 在 Windows 发布构建中隐藏控制台窗口。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    sharescreen_app::run();
}
