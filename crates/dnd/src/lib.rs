//! 平台文件拖拽（DnD）信令状态机与系统文件管理器揭示工具。
//!
//! 产品语义（MVP 落盘）：
//! 1. 用户在源机发起拖拽（或拖入窗口/文件选择器）并穿越焦点到目标机；
//! 2. 释放后由 `transfer` 通过独立 QUIC `File` 流传输至目标机落盘目录；
//! 3. 拖拽进行中禁止自动抢占主控，避免传输会话中断。

use std::path::Path;
use std::process::Command;

/// 跨机拖拽会话状态。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum DragState {
    /// 空闲，无进行中的拖拽。
    #[default]
    Idle,
    /// 源机正在拖拽文件等待跨屏放下。
    Dragging {
        source_id: String,
        files: Vec<String>,
    },
}

impl DragState {
    /// 当前是否处于拖拽会话中。
    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        matches!(self, Self::Dragging { .. })
    }
}

/// 当前平台拖拽能力是否已就绪（R5 落地跨机文件投递 MVP）。
#[must_use]
pub const fn is_ready() -> bool {
    true
}

/// 在系统文件管理器中定位并高亮显示已落盘文件。
pub fn reveal_in_file_manager(path: &Path) {
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg("-R").arg(path).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let target = path.parent().unwrap_or(path);
        let _ = Command::new("xdg-open").arg(target).spawn();
    }
}
