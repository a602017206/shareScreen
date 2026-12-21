//! Tauri IPC 结构化错误类型，避免向前端暴露裸字符串。

use serde::Serialize;
use sharescreen_node::NodeError;

/// 返回给前端的统一错误结构。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UiError {
    /// 稳定错误分类码，供前端区分展示或国际化处理。
    pub code: &'static str,
    /// 面向用户的中文错误描述。
    pub message: String,
}

impl From<NodeError> for UiError {
    fn from(value: NodeError) -> Self {
        let code = match &value {
            NodeError::ConfigIo(_) => "CONFIG_IO",
            NodeError::ConfigFormat(_) => "CONFIG_FORMAT",
            NodeError::Net(_) => "NET_ERROR",
            NodeError::Input(_) => "INPUT_ERROR",
            NodeError::InvalidArgument(_) => "INVALID_ARGUMENT",
        };
        Self {
            code,
            message: value.to_string(),
        }
    }
}
