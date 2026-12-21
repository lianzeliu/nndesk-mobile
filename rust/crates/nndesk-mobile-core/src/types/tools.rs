//! 流式双向文件浏览/传输队列 UniFFI 跨语言 DTO 定义。
//!
//! @author kongweiguang

use nndesk_domain::{TransferDirection, TransferState};
use nndesk_protocol::{RemoteFsEntry, RemoteFsEntryKind};

/// 双向文件传输任务队列实时回调接口。
#[uniffi::export(with_foreign)]
pub trait MobileTransferListener: Send + Sync {
    /// 上传/下载进度、吞吐率或 BLAKE3 完整性校验状态更新。
    fn on_transfers_updated(&self, items: Vec<MobileTransferItem>);
}

/// 远端文件浏览器条目类型。
#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum MobileFsEntryKind {
    Drive,
    Directory,
    File,
}

impl From<RemoteFsEntryKind> for MobileFsEntryKind {
    /// 从协议层 `RemoteFsEntryKind` 映射。
    fn from(value: RemoteFsEntryKind) -> Self {
        match value {
            RemoteFsEntryKind::Drive => Self::Drive,
            RemoteFsEntryKind::Directory => Self::Directory,
            RemoteFsEntryKind::File => Self::File,
        }
    }
}

/// 远端目录单条文件/文件夹项。
#[derive(Clone, Debug, Eq, PartialEq, uniffi::Record)]
pub struct MobileFsEntry {
    pub name: String,
    pub path: String,
    pub kind: MobileFsEntryKind,
    pub size_bytes: i64,
    pub modified_unix_secs: i64,
}

impl From<RemoteFsEntry> for MobileFsEntry {
    /// 从协议层 `RemoteFsEntry` 映射（目录优先排序在客户端统一保障）。
    fn from(entry: RemoteFsEntry) -> Self {
        Self {
            name: entry.name,
            path: entry.path,
            kind: MobileFsEntryKind::from(entry.kind),
            size_bytes: entry.size_bytes.min(i64::MAX as u64) as i64,
            modified_unix_secs: entry.modified_unix_secs,
        }
    }
}

/// 远端目录列举快照。
#[derive(Clone, Debug, Eq, PartialEq, uniffi::Record)]
pub struct MobileFsDirectoryListing {
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<MobileFsEntry>,
}

/// 文件传输方向。
#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum MobileTransferDirection {
    Upload,
    Download,
}

impl From<TransferDirection> for MobileTransferDirection {
    /// 从领域层 `TransferDirection` 转换。
    fn from(value: TransferDirection) -> Self {
        match value {
            TransferDirection::Upload => Self::Upload,
            TransferDirection::Download => Self::Download,
        }
    }
}

/// 文件传输任务状态。
#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum MobileTransferState {
    Queued,
    InProgress,
    Paused,
    Verifying,
    Completed,
    Cancelled,
    Failed,
}

impl From<TransferState> for MobileTransferState {
    /// 从领域层 `TransferState` 转换。
    fn from(value: TransferState) -> Self {
        match value {
            TransferState::Queued => Self::Queued,
            TransferState::InProgress => Self::InProgress,
            TransferState::Paused => Self::Paused,
            TransferState::Verifying => Self::Verifying,
            TransferState::Completed => Self::Completed,
            TransferState::Cancelled => Self::Cancelled,
            TransferState::Failed => Self::Failed,
        }
    }
}

/// 传输任务队列单条实时状态。
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MobileTransferItem {
    pub transfer_id: String,
    pub direction: MobileTransferDirection,
    pub file_name: String,
    pub local_path: String,
    pub remote_path: String,
    pub total_bytes: i64,
    pub transferred_bytes: i64,
    pub bytes_per_sec: i64,
    pub progress_ratio: f32,
    pub state: MobileTransferState,
    pub blake3_hex: Option<String>,
    pub blake3_verified: bool,
    pub error_message: Option<String>,
}
