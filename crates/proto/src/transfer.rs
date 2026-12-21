//! 跨机文件拖拽信令与 `StreamKind::File` 二进制传输帧契约。

use serde::{Deserialize, Serialize};

/// 目标机同名文件冲突处理策略。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConflictPolicy {
    /// 自动追加数字后缀（例如 `file (1).txt`），默认策略。
    #[default]
    Rename,
    /// 直接覆盖已有文件。
    Overwrite,
    /// 若目标已存在则跳过落盘。
    Skip,
}

/// 传输方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransferDirection {
    /// 本机发送给远端。
    Send,
    /// 从远端接收落盘。
    Receive,
}

/// 传输任务状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransferState {
    Pending,
    InProgress,
    Completed,
    Failed,
    Cancelled,
}

/// 面向前端展示的单文件传输进度快照。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferProgress {
    /// 唯一传输任务 ID。
    pub transfer_id: String,
    /// 发送或接收。
    pub direction: TransferDirection,
    /// 对端设备 ID。
    pub peer_id: String,
    /// 显示文件名。
    pub file_name: String,
    /// 文件总字节数。
    pub total_bytes: u64,
    /// 已传输字节数。
    pub transferred_bytes: u64,
    /// 当前状态。
    pub status: TransferState,
    /// 接收完成后在本机落盘的完整路径。
    pub saved_path: String,
    /// 失败原因（仅 `Failed` 时非空）。
    pub error: String,
}

/// 在独立 `StreamKind::File` 双向流上传输的二进制控制/分片帧。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileFrame {
    /// 发送端首帧：宣告文件元数据、总大小与整文件 SHA-256 校验摘要。
    Offer {
        transfer_id: String,
        file_name: String,
        relative_path: String,
        total_bytes: u64,
        sha256_hex: String,
        conflict_policy: ConflictPolicy,
    },
    /// 文件内容分片（默认每片 256 KiB）。
    Chunk {
        transfer_id: String,
        offset: u64,
        data: Vec<u8>,
    },
    /// 发送端结束标记，触发接收端校验 SHA-256 与重命名落盘。
    Done { transfer_id: String },
    /// 接收端最终确认回执。
    Ack {
        transfer_id: String,
        ok: bool,
        saved_path: String,
        message: String,
    },
    /// 任一侧主动中止传输。
    Abort { transfer_id: String, reason: String },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{FRAME_HEADER_LEN, decode_header, decode_payload, encode_frame};

    #[test]
    fn file_frame_binary_round_trip() {
        let frame = FileFrame::Offer {
            transfer_id: "tx-1".to_owned(),
            file_name: "demo.bin".to_owned(),
            relative_path: "sub/demo.bin".to_owned(),
            total_bytes: 1024,
            sha256_hex: "abc123".to_owned(),
            conflict_policy: ConflictPolicy::Rename,
        };
        let bytes = encode_frame(&frame).expect("encode file frame");
        let hdr: [u8; FRAME_HEADER_LEN] = bytes[..FRAME_HEADER_LEN].try_into().expect("hdr");
        let len = decode_header(hdr).expect("header");
        let decoded: FileFrame =
            decode_payload(&bytes[FRAME_HEADER_LEN..FRAME_HEADER_LEN + len]).expect("decode");
        assert_eq!(decoded, frame);
    }
}
