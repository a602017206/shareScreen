//! 跨机文件分片传输、SHA-256 校验、路径安全净化与冲突策略。
//!
//! 本 crate 独立于键鼠输入流，所有读写均通过异步分片与临时 `.part` 文件执行。

use std::fs;
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};
use sharescreen_proto::frame::{
    FRAME_HEADER_LEN, FrameError, decode_header, decode_payload, encode_frame,
};
use sharescreen_proto::transfer::{
    ConflictPolicy, FileFrame, TransferDirection, TransferProgress, TransferState,
};
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use uuid::Uuid;

/// 默认文件分片大小（256 KiB），避免单帧过大并保持独立流调度粒度。
pub const DEFAULT_CHUNK_BYTES: usize = 256 * 1024;

/// 相对路径最大允许目录深度（防恶意深层嵌套路径）。
const MAX_PATH_DEPTH: usize = 8;

/// 传输进度回调函数类型。
pub type ProgressCallback = Box<dyn Fn(TransferProgress) + Send + Sync>;

/// 文件传输错误。
#[derive(Debug, Error)]
pub enum TransferError {
    /// 读写本地文件或传输流失败。
    #[error("文件 I/O 错误: {0}")]
    Io(#[from] std::io::Error),
    /// 二进制帧编解码或校验失败。
    #[error("传输帧错误: {0}")]
    Frame(#[from] FrameError),
    /// 路径非法（如包含 `..`、绝对路径或深度超限）。
    #[error("非法文件路径: {0}")]
    InvalidPath(String),
    /// 整文件校验或协议流程失败。
    #[error("{0}")]
    Protocol(String),
}

/// 净化对端发来的相对路径，防路径穿越（禁止 `..`、绝对路径、盘符、空路径与过深目录）。
///
/// # Errors
/// 路径包含非法组件或深度超过 [`MAX_PATH_DEPTH`] 时返回 [`TransferError::InvalidPath`]。
pub fn sanitize_relative_path(raw: &str) -> Result<PathBuf, TransferError> {
    let normalized = raw.replace('\\', "/");
    let trimmed = normalized.trim();
    if trimmed.is_empty() {
        return Err(TransferError::InvalidPath("文件名为空".to_owned()));
    }
    let candidate = Path::new(trimmed);
    let mut clean = PathBuf::new();
    let mut depth = 0usize;

    for comp in candidate.components() {
        match comp {
            Component::Normal(part) => {
                let s = part.to_string_lossy();
                if s.is_empty() || s.contains('\0') || s.contains(':') {
                    return Err(TransferError::InvalidPath(format!("包含非法字符: {s}")));
                }
                depth += 1;
                if depth > MAX_PATH_DEPTH {
                    return Err(TransferError::InvalidPath("目录深度超过限制".to_owned()));
                }
                clean.push(part);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(TransferError::InvalidPath(format!(
                    "禁止路径穿越或绝对路径: {raw}"
                )));
            }
        }
    }

    if clean.as_os_str().is_empty() {
        return Err(TransferError::InvalidPath("无效相对路径".to_owned()));
    }
    Ok(clean)
}

/// 根据冲突策略解析最终落盘路径；返回 `Ok(None)` 表示策略为 `Skip` 且目标已存在。
///
/// # Errors
/// 当父目录创建失败时返回 [`TransferError::Io`]。
pub fn resolve_target_path(
    base_dir: &Path,
    safe_rel: &Path,
    policy: ConflictPolicy,
) -> Result<Option<PathBuf>, TransferError> {
    let target = base_dir.join(safe_rel);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    if !target.exists() {
        return Ok(Some(target));
    }
    match policy {
        ConflictPolicy::Overwrite => Ok(Some(target)),
        ConflictPolicy::Skip => Ok(None),
        ConflictPolicy::Rename => {
            let stem = target
                .file_stem()
                .map_or_else(|| "file".to_owned(), |s| s.to_string_lossy().into_owned());
            let ext = target
                .extension()
                .map(|e| format!(".{}", e.to_string_lossy()))
                .unwrap_or_default();
            let parent = target.parent().unwrap_or(base_dir);
            for idx in 1..=9999u32 {
                let candidate = parent.join(format!("{stem} ({idx}){ext}"));
                if !candidate.exists() {
                    return Ok(Some(candidate));
                }
            }
            Err(TransferError::Protocol("同名文件重命名次数超限".to_owned()))
        }
    }
}

/// 计算本地文件的 SHA-256（小写十六进制）与总字节数。
///
/// # Errors
/// 读取文件失败时返回 [`TransferError::Io`]。
pub async fn compute_file_sha256(path: &Path) -> Result<(u64, String), TransferError> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; DEFAULT_CHUNK_BYTES];
    let mut total: u64 = 0;

    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }

    Ok((total, hex::encode(hasher.finalize())))
}

/// 在任意异步双向流上发送单个文件（Offer -> Chunk... -> Done -> 等待 Ack）。
///
/// # Errors
/// 读文件、流 I/O 失败或对端拒绝/校验失败时返回 [`TransferError`]。
pub async fn send_file_over_stream<S, R>(
    send: &mut S,
    recv: &mut R,
    peer_id: &str,
    file_path: &Path,
    conflict_policy: ConflictPolicy,
    on_progress: &ProgressCallback,
) -> Result<TransferProgress, TransferError>
where
    S: AsyncWrite + Unpin,
    R: AsyncRead + Unpin,
{
    let file_name = file_path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .ok_or_else(|| TransferError::InvalidPath("缺少文件名".to_owned()))?;
    let safe_rel = sanitize_relative_path(&file_name)?;
    let (total_bytes, sha256_hex) = compute_file_sha256(file_path).await?;
    let transfer_id = Uuid::new_v4().to_string();

    let mut progress = TransferProgress {
        transfer_id: transfer_id.clone(),
        direction: TransferDirection::Send,
        peer_id: peer_id.to_owned(),
        file_name: file_name.clone(),
        total_bytes,
        transferred_bytes: 0,
        status: TransferState::InProgress,
        saved_path: String::new(),
        error: String::new(),
    };
    on_progress(progress.clone());

    write_file_frame(
        send,
        &FileFrame::Offer {
            transfer_id: transfer_id.clone(),
            file_name,
            relative_path: safe_rel.to_string_lossy().into_owned(),
            total_bytes,
            sha256_hex,
            conflict_policy,
        },
    )
    .await?;

    let mut file = tokio::fs::File::open(file_path).await?;
    let mut buf = vec![0u8; DEFAULT_CHUNK_BYTES];
    let mut offset: u64 = 0;

    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        write_file_frame(
            send,
            &FileFrame::Chunk {
                transfer_id: transfer_id.clone(),
                offset,
                data: buf[..n].to_vec(),
            },
        )
        .await?;
        offset = offset.saturating_add(n as u64);
        progress.transferred_bytes = offset;
        on_progress(progress.clone());
    }

    write_file_frame(
        send,
        &FileFrame::Done {
            transfer_id: transfer_id.clone(),
        },
    )
    .await?;
    send.flush().await?;

    match read_file_frame(recv).await? {
        FileFrame::Ack {
            ok: true,
            saved_path,
            ..
        } => {
            progress.status = TransferState::Completed;
            progress.saved_path = saved_path;
            on_progress(progress.clone());
            Ok(progress)
        }
        FileFrame::Ack {
            ok: false, message, ..
        }
        | FileFrame::Abort {
            reason: message, ..
        } => {
            progress.status = TransferState::Failed;
            progress.error.clone_from(&message);
            on_progress(progress.clone());
            Err(TransferError::Protocol(message))
        }
        _ => Err(TransferError::Protocol("收到意外的传输确认帧".to_owned())),
    }
}

/// 在任意异步双向流上接收单个文件：写入临时 `.part` 文件，校验 SHA-256，完成后重命名落盘。
///
/// 无论成功或失败，均确保清理未完成的 `.part` 临时文件。
///
/// # Errors
/// 路径非法、校验失败或流中断时返回 [`TransferError`]。
pub async fn receive_file_over_stream<S, R>(
    send: &mut S,
    recv: &mut R,
    peer_id: &str,
    download_dir: &Path,
    default_policy: ConflictPolicy,
    on_progress: &ProgressCallback,
) -> Result<TransferProgress, TransferError>
where
    S: AsyncWrite + Unpin,
    R: AsyncRead + Unpin,
{
    let first = read_file_frame(recv).await?;
    let FileFrame::Offer {
        transfer_id,
        file_name,
        relative_path,
        total_bytes,
        sha256_hex,
        conflict_policy,
    } = first
    else {
        return Err(TransferError::Protocol(
            "首帧必须为 FileFrame::Offer".to_owned(),
        ));
    };

    let safe_rel = match sanitize_relative_path(&relative_path) {
        Ok(p) => p,
        Err(err) => {
            let _ = write_file_frame(
                send,
                &FileFrame::Ack {
                    transfer_id,
                    ok: false,
                    saved_path: String::new(),
                    message: err.to_string(),
                },
            )
            .await;
            return Err(err);
        }
    };

    let effective_policy = if conflict_policy == ConflictPolicy::Rename {
        default_policy
    } else {
        conflict_policy
    };

    let target_opt = resolve_target_path(download_dir, &safe_rel, effective_policy)?;
    let Some(target_path) = target_opt else {
        let _ = write_file_frame(
            send,
            &FileFrame::Ack {
                transfer_id: transfer_id.clone(),
                ok: true,
                saved_path: String::new(),
                message: "已跳过同名文件".to_owned(),
            },
        )
        .await;
        let skipped = TransferProgress {
            transfer_id,
            direction: TransferDirection::Receive,
            peer_id: peer_id.to_owned(),
            file_name,
            total_bytes,
            transferred_bytes: 0,
            status: TransferState::Completed,
            saved_path: String::new(),
            error: String::new(),
        };
        on_progress(skipped.clone());
        return Ok(skipped);
    };

    let temp_path = target_path.with_extension(format!("part-{}", Uuid::new_v4()));
    let mut progress = TransferProgress {
        transfer_id: transfer_id.clone(),
        direction: TransferDirection::Receive,
        peer_id: peer_id.to_owned(),
        file_name,
        total_bytes,
        transferred_bytes: 0,
        status: TransferState::InProgress,
        saved_path: String::new(),
        error: String::new(),
    };
    on_progress(progress.clone());

    let result = receive_into_temp(
        recv,
        &temp_path,
        &transfer_id,
        total_bytes,
        &sha256_hex,
        &mut progress,
        on_progress,
    )
    .await;

    match result {
        Ok(()) => {
            if let Err(err) = tokio::fs::rename(&temp_path, &target_path).await {
                let _ = tokio::fs::remove_file(&temp_path).await;
                let msg = err.to_string();
                let _ = write_file_frame(
                    send,
                    &FileFrame::Ack {
                        transfer_id,
                        ok: false,
                        saved_path: String::new(),
                        message: msg.clone(),
                    },
                )
                .await;
                progress.status = TransferState::Failed;
                progress.error = msg;
                on_progress(progress.clone());
                return Err(TransferError::Io(err));
            }
            let saved = target_path.to_string_lossy().into_owned();
            let _ = write_file_frame(
                send,
                &FileFrame::Ack {
                    transfer_id,
                    ok: true,
                    saved_path: saved.clone(),
                    message: "传输完成".to_owned(),
                },
            )
            .await;
            let _ = send.flush().await;
            progress.status = TransferState::Completed;
            progress.saved_path = saved;
            on_progress(progress.clone());
            Ok(progress)
        }
        Err(err) => {
            let _ = tokio::fs::remove_file(&temp_path).await;
            let msg = err.to_string();
            let _ = write_file_frame(
                send,
                &FileFrame::Ack {
                    transfer_id,
                    ok: false,
                    saved_path: String::new(),
                    message: msg.clone(),
                },
            )
            .await;
            let _ = send.flush().await;
            progress.status = TransferState::Failed;
            progress.error = msg;
            on_progress(progress.clone());
            Err(err)
        }
    }
}

async fn receive_into_temp<R: AsyncRead + Unpin>(
    recv: &mut R,
    temp_path: &Path,
    transfer_id: &str,
    expected_bytes: u64,
    expected_sha256: &str,
    progress: &mut TransferProgress,
    on_progress: &ProgressCallback,
) -> Result<(), TransferError> {
    let mut temp_file = tokio::fs::File::create(temp_path).await?;
    let mut hasher = Sha256::new();
    let mut received: u64 = 0;

    loop {
        match read_file_frame(recv).await? {
            FileFrame::Chunk {
                transfer_id: tid,
                offset,
                data,
            } => {
                if tid != transfer_id || offset != received {
                    return Err(TransferError::Protocol(
                        "分片偏移或任务 ID 不一致".to_owned(),
                    ));
                }
                temp_file.write_all(&data).await?;
                hasher.update(&data);
                received = received.saturating_add(data.len() as u64);
                progress.transferred_bytes = received;
                on_progress(progress.clone());
            }
            FileFrame::Done { transfer_id: tid } => {
                if tid != transfer_id {
                    return Err(TransferError::Protocol("结束帧任务 ID 不一致".to_owned()));
                }
                break;
            }
            FileFrame::Abort { reason, .. } => {
                return Err(TransferError::Protocol(format!("对端已取消: {reason}")));
            }
            _ => return Err(TransferError::Protocol("收到意外的文件传输帧".to_owned())),
        }
    }

    temp_file.flush().await?;
    drop(temp_file);

    if received != expected_bytes {
        return Err(TransferError::Protocol(format!(
            "文件大小不匹配: 期望 {expected_bytes} 字节，实际 {received} 字节"
        )));
    }
    let actual_hash = hex::encode(hasher.finalize());
    if actual_hash != expected_sha256 {
        return Err(TransferError::Protocol("SHA-256 校验失败".to_owned()));
    }
    Ok(())
}

async fn write_file_frame<S: AsyncWrite + Unpin>(
    send: &mut S,
    frame: &FileFrame,
) -> Result<(), TransferError> {
    let bytes = encode_frame(frame)?;
    send.write_all(&bytes).await?;
    Ok(())
}

async fn read_file_frame<R: AsyncRead + Unpin>(recv: &mut R) -> Result<FileFrame, TransferError> {
    let mut header = [0u8; FRAME_HEADER_LEN];
    recv.read_exact(&mut header).await?;
    let len = decode_header(header)?;
    let mut body = vec![0u8; len];
    recv.read_exact(&mut body).await?;
    Ok(decode_payload(&body)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_rejects_traversal_and_absolute_paths() {
        assert!(sanitize_relative_path("../secret.txt").is_err());
        assert!(sanitize_relative_path("a/../../b").is_err());
        assert!(sanitize_relative_path("/etc/passwd").is_err());
        assert!(sanitize_relative_path("C:\\Windows\\system32").is_err());
        assert!(sanitize_relative_path("").is_err());
        assert_eq!(
            sanitize_relative_path("docs/report.pdf").expect("valid rel"),
            PathBuf::from("docs/report.pdf")
        );
    }

    #[test]
    fn conflict_policy_handles_rename_overwrite_and_skip() {
        let dir = std::env::temp_dir().join(format!("sharescreen-conflict-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("mkdir");
        let existing = dir.join("note.txt");
        fs::write(&existing, b"old").expect("write");

        let renamed = resolve_target_path(&dir, Path::new("note.txt"), ConflictPolicy::Rename)
            .expect("rename")
            .expect("some");
        assert_eq!(renamed, dir.join("note (1).txt"));

        let overwritten =
            resolve_target_path(&dir, Path::new("note.txt"), ConflictPolicy::Overwrite)
                .expect("overwrite")
                .expect("some");
        assert_eq!(overwritten, existing);

        let skipped =
            resolve_target_path(&dir, Path::new("note.txt"), ConflictPolicy::Skip).expect("skip");
        assert!(skipped.is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn stream_transfers_and_verifies_file_integrity() {
        let src_dir = std::env::temp_dir().join(format!("sharescreen-tx-src-{}", Uuid::new_v4()));
        let dst_dir = std::env::temp_dir().join(format!("sharescreen-tx-dst-{}", Uuid::new_v4()));
        fs::create_dir_all(&src_dir).expect("mkdir src");
        fs::create_dir_all(&dst_dir).expect("mkdir dst");

        // 构造超过多个 256KiB 分片的测试文件（~1.1 MiB）。
        let src_file = src_dir.join("bundle.bin");
        let payload: Vec<u8> = (0..1_100_000usize).map(|i| (i % 251) as u8).collect();
        fs::write(&src_file, &payload).expect("write payload");

        let (mut client_a, mut client_b) = tokio::io::duplex(64 * 1024);
        let (mut a_read, mut a_write) = tokio::io::split(&mut client_a);
        let (mut b_read, mut b_write) = tokio::io::split(&mut client_b);

        let cb_send: ProgressCallback = Box::new(|_| {});
        let cb_recv: ProgressCallback = Box::new(|_| {});

        let (send_res, recv_res) = tokio::join!(
            send_file_over_stream(
                &mut a_write,
                &mut a_read,
                "peer-b",
                &src_file,
                ConflictPolicy::Rename,
                &cb_send,
            ),
            receive_file_over_stream(
                &mut b_write,
                &mut b_read,
                "peer-a",
                &dst_dir,
                ConflictPolicy::Rename,
                &cb_recv,
            )
        );

        let sent = send_res.expect("send ok");
        let received = recv_res.expect("recv ok");
        assert_eq!(sent.status, TransferState::Completed);
        assert_eq!(received.status, TransferState::Completed);
        assert_eq!(fs::read(&received.saved_path).expect("read dst"), payload);

        let _ = fs::remove_dir_all(&src_dir);
        let _ = fs::remove_dir_all(&dst_dir);
    }
}
