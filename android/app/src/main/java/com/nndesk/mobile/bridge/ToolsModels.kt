// @author kongweiguang
package com.nndesk.mobile.bridge

import androidx.compose.runtime.Immutable

/**
 * 远端文件系统条目分类（盘符/根目录、文件夹、普通文件）。
 */
enum class RemoteEntryKind {
    DRIVE,
    DIRECTORY,
    FILE,
}

/**
 * 远端目录浏览器单条项目元数据。
 */
@Immutable
data class RemoteFsEntryUi(
    val name: String,
    val path: String,
    val kind: RemoteEntryKind,
    val sizeBytes: Long = 0L,
    val modifiedUnixSecs: Long = 0L,
)

/**
 * 文件传输方向（相对手机主控端视角）。
 */
enum class TransferDirectionUi {
    UPLOAD,
    DOWNLOAD,
}

/**
 * 文件传输显式阶段，包含 `VERIFYING` 增量 BLAKE3 完整性终验阶段。
 */
enum class TransferPhaseUi {
    QUEUED,
    IN_PROGRESS,
    PAUSED,
    VERIFYING,
    COMPLETED,
    CANCELLED,
    FAILED,
}

/**
 * 单条双向文件传输任务实时状态。
 */
@Immutable
data class TransferItemUi(
    val transferId: String,
    val direction: TransferDirectionUi,
    val fileName: String,
    val localPathOrUri: String,
    val remotePath: String,
    val totalBytes: Long,
    val transferredBytes: Long,
    val bytesPerSec: Long = 0L,
    val state: TransferPhaseUi = TransferPhaseUi.QUEUED,
    val blake3Hex: String? = null,
    val blake3Verified: Boolean = false,
    val errorMessage: String? = null,
) {
    /**
     * 计算 `[0f, 1f]` 范围内的传输进度比例，防零字节文件除零异常。
     */
    val progressRatio: Float
        get() = if (totalBytes <= 0L) {
            if (state == TransferPhaseUi.COMPLETED) 1f else 0f
        } else {
            (transferredBytes.toDouble() / totalBytes.toDouble()).toFloat().coerceIn(0f, 1f)
        }
}

/**
 * 文件浏览与双向传输页/抽屉完整响应式状态。
 */
@Immutable
data class FileTransferUiState(
    val peerName: String = "远端主机",
    val endpointId: String = "",
    val currentPath: String = "",
    val parentPath: String? = null,
    val entries: List<RemoteFsEntryUi> = emptyList(),
    val loadingDirectory: Boolean = false,
    val directoryError: String? = null,
    val transfers: List<TransferItemUi> = emptyList(),
    val statusMessage: String? = null,
)
