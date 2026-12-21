//! 平台键鼠输入适配层（捕获、注入、光标控制、多显示器枚举与权限检测）。
//!
//! 职责：按 `#[cfg(target_os = "...")]` 隔离 macOS、Windows 与 Linux 实现。

pub mod keymap;

#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
mod linux;

use sharescreen_proto::input::InputKind;
use sharescreen_proto::{DisplayInfo, PlatformStatus};
use thiserror::Error;

/// 本地输入事件捕获回调：返回 `true` 表示抑制本机原生事件（当焦点在远程或发生穿越时）。
pub type CaptureCallback = Box<dyn Fn(InputKind, f64, f64) -> bool + Send + Sync>;

/// 输入子系统错误。
#[derive(Debug, Error)]
pub enum InputError {
    /// 缺少系统授权（如 macOS 辅助功能/输入监控）。
    #[error("{0}")]
    PermissionDenied(String),
    /// 当前平台或里程碑尚未实现。
    #[error("{0}")]
    Unsupported(&'static str),
    /// 底层 OS API 调用失败。
    #[error("平台输入错误: {0}")]
    Platform(String),
}

/// 跨平台输入后端统一封装。
pub struct PlatformInput {
    #[cfg(target_os = "macos")]
    inner: macos::PlatformInput,
    #[cfg(target_os = "windows")]
    inner: windows::PlatformInput,
    #[cfg(target_os = "linux")]
    inner: linux::PlatformInput,
}

impl Default for PlatformInput {
    fn default() -> Self {
        Self::new()
    }
}

impl PlatformInput {
    /// 创建当前平台输入后端。
    #[must_use]
    pub fn new() -> Self {
        Self {
            #[cfg(target_os = "macos")]
            inner: macos::PlatformInput::new(),
            #[cfg(target_os = "windows")]
            inner: windows::PlatformInput::new(),
            #[cfg(target_os = "linux")]
            inner: linux::PlatformInput::new(),
        }
    }

    /// 枚举当前活跃显示器列表（主显示器优先）。
    #[must_use]
    pub fn displays(&self) -> Vec<DisplayInfo> {
        self.inner.displays()
    }

    /// 返回主显示器逻辑尺寸（点/像素）。
    #[must_use]
    pub fn screen_size(&self) -> (f64, f64) {
        self.inner.screen_size()
    }

    /// 启动全局键鼠捕获（仅在成为 Controller 且用户启用时调用）。
    ///
    /// # Errors
    /// 缺少权限或平台暂不支持时返回 [`InputError`]。
    pub fn start_capture(&self, handler: CaptureCallback) -> Result<(), InputError> {
        self.inner.start_capture(handler)
    }

    /// 停止全局键鼠捕获并恢复光标显示。
    pub fn stop_capture(&self) {
        self.inner.stop_capture();
    }

    /// 控制是否隐藏并解耦本机光标（焦点在远程时隐藏）。
    pub fn set_cursor_hidden(&self, hidden: bool) {
        self.inner.set_cursor_hidden(hidden);
    }

    /// 将本机光标移动至指定坐标并恢复关联。
    pub fn warp_cursor(&self, x: f64, y: f64) {
        self.inner.warp_cursor(x, y);
    }

    /// 将远端逻辑输入事件注入本机。
    ///
    /// # Errors
    /// 创建原生事件失败或平台暂不支持时返回 [`InputError`]。
    pub fn inject(&self, kind: &InputKind) -> Result<(), InputError> {
        self.inner.inject(kind)
    }
}

/// 返回当前运行平台的支持态势与中文状态说明。
#[must_use]
pub fn current_platform_status() -> PlatformStatus {
    #[cfg(target_os = "macos")]
    {
        macos::platform_status()
    }
    #[cfg(target_os = "windows")]
    {
        windows::platform_status()
    }
    #[cfg(target_os = "linux")]
    {
        linux::platform_status()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        PlatformStatus {
            os: std::env::consts::OS.to_owned(),
            supported: false,
            input_ready: false,
            drag_drop_ready: false,
            message: "当前操作系统不在首发支持范围。".to_owned(),
        }
    }
}

/// 检查当前平台键鼠输入所需权限；返回空字符串表示已满足或无需额外授权。
#[must_use]
pub fn check_input_permission() -> String {
    #[cfg(target_os = "macos")]
    {
        macos::check_permission()
    }
    #[cfg(target_os = "windows")]
    {
        windows::check_permission()
    }
    #[cfg(target_os = "linux")]
    {
        linux::check_permission()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        String::new()
    }
}

/// 弹出平台授权引导（例如 macOS 打开「辅助功能」系统设置）。
pub fn prompt_input_permission() {
    #[cfg(target_os = "macos")]
    {
        macos::prompt_permission();
    }
    #[cfg(target_os = "windows")]
    {
        windows::prompt_permission();
    }
    #[cfg(target_os = "linux")]
    {
        linux::prompt_permission();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_status_has_non_empty_os_and_message() {
        let status = current_platform_status();
        assert!(!status.os.is_empty());
        assert!(!status.message.is_empty());
    }

    #[test]
    fn displays_returns_at_least_one_primary_display() {
        let input = PlatformInput::new();
        let displays = input.displays();
        assert!(!displays.is_empty());
        assert!(displays[0].width >= 100);
        assert!(displays[0].height >= 100);
    }
}
