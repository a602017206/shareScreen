//! Linux 平台输入适配占位（按计划后置至 R7）。

use sharescreen_proto::input::InputKind;
use sharescreen_proto::{DisplayInfo, PlatformStatus};

use crate::{CaptureCallback, InputError};

/// Linux 平台输入后端占位（R7 实现）。
#[derive(Default)]
pub struct PlatformInput;

impl PlatformInput {
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    pub(crate) fn displays(&self) -> Vec<DisplayInfo> {
        vec![DisplayInfo::default_primary()]
    }

    pub(crate) fn screen_size(&self) -> (f64, f64) {
        (1920.0, 1080.0)
    }

    pub(crate) fn start_capture(&self, _handler: CaptureCallback) -> Result<(), InputError> {
        Err(InputError::Unsupported("Linux 输入捕获已后置至 R7"))
    }

    pub(crate) fn stop_capture(&self) {}

    pub(crate) fn set_cursor_hidden(&self, _hidden: bool) {}

    pub(crate) fn warp_cursor(&self, _x: f64, _y: f64) {}

    pub(crate) fn inject(&self, _kind: &InputKind) -> Result<(), InputError> {
        Err(InputError::Unsupported("Linux 输入注入已后置至 R7"))
    }
}

/// 返回 Linux 平台能力态势。
pub(crate) fn platform_status() -> PlatformStatus {
    PlatformStatus {
        os: "Linux".to_owned(),
        supported: false,
        input_ready: false,
        drag_drop_ready: false,
        message: "Linux 已后置至 R7，当前版本仅提供桌面壳与集群联调预留。".to_owned(),
    }
}

/// Linux 暂不执行前置权限检测。
pub(crate) fn check_permission() -> String {
    String::new()
}

pub(crate) fn prompt_permission() {}
