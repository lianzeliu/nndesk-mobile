// @author kongweiguang
package com.nndesk.mobile.bridge

import android.net.Uri
import java.util.UUID
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

/**
 * 内存可交互文件传输控制器实现，供预览与单元测试驱动目录浏览及任务队列状态机。
 */
class FakeFileTransferController(
    peerName: String = "bwy-workstation",
    endpointId: String = "75181fff98ab45ef0ac4",
) : FileTransferController {
    private val _state = MutableStateFlow(
        FileTransferUiState(
            peerName = peerName,
            endpointId = endpointId,
            currentPath = "C:\\Users\\kong\\Desktop",
            parentPath = "C:\\Users\\kong",
            entries = listOf(
                RemoteFsEntryUi("Projects", "C:\\Users\\kong\\Desktop\\Projects", RemoteEntryKind.DIRECTORY, 0L, 1_733_000_000L),
                RemoteFsEntryUi("architecture.pdf", "C:\\Users\\kong\\Desktop\\architecture.pdf", RemoteEntryKind.FILE, 4_280_320L, 1_733_010_000L),
                RemoteFsEntryUi("release-notes.md", "C:\\Users\\kong\\Desktop\\release-notes.md", RemoteEntryKind.FILE, 18_432L, 1_733_020_000L),
            ),
        ),
    )
    override val state: StateFlow<FileTransferUiState> = _state.asStateFlow()

    override fun navigateToRoots() {
        _state.update {
            it.copy(
                currentPath = "",
                parentPath = null,
                entries = listOf(
                    RemoteFsEntryUi("C:\\", "C:\\", RemoteEntryKind.DRIVE),
                    RemoteFsEntryUi("D:\\", "D:\\", RemoteEntryKind.DRIVE),
                ),
                directoryError = null,
            )
        }
    }

    override fun navigateTo(path: String) {
        _state.update {
            it.copy(
                currentPath = path,
                parentPath = path.substringBeforeLast('\\', "").ifEmpty { null },
                directoryError = null,
            )
        }
    }

    override fun navigateUp() {
        val parent = _state.value.parentPath
        if (parent == null) navigateToRoots() else navigateTo(parent)
    }

    override fun refreshDirectory() {
        _state.update { it.copy(loadingDirectory = false, directoryError = null) }
    }

    override fun createRemoteDirectory(name: String) {
        val trimmed = name.trim()
        if (trimmed.isEmpty()) return
        _state.update { cur ->
            val sep = if (cur.currentPath.endsWith("\\") || cur.currentPath.endsWith("/")) "" else "\\"
            val newEntry = RemoteFsEntryUi(
                name = trimmed,
                path = "${cur.currentPath}$sep$trimmed",
                kind = RemoteEntryKind.DIRECTORY,
                modifiedUnixSecs = System.currentTimeMillis() / 1000L,
            )
            cur.copy(
                entries = listOf(newEntry) + cur.entries,
                statusMessage = "已新建文件夹 $trimmed",
            )
        }
    }

    override fun uploadUris(uris: List<Uri>) {
        if (uris.isEmpty()) return
        _state.update { cur ->
            val added = uris.mapIndexed { idx, uri ->
                val name = uri.lastPathSegment?.substringAfterLast('/') ?: "upload-$idx.bin"
                TransferItemUi(
                    transferId = UUID.randomUUID().toString(),
                    direction = TransferDirectionUi.UPLOAD,
                    fileName = name,
                    localPathOrUri = uri.toString(),
                    remotePath = "${cur.currentPath}\\$name",
                    totalBytes = 1_048_576L,
                    transferredBytes = 1_048_576L,
                    bytesPerSec = 12_500_000L,
                    state = TransferPhaseUi.COMPLETED,
                    blake3Verified = true,
                )
            }
            cur.copy(transfers = added + cur.transfers)
        }
    }

    override fun downloadToUri(remoteFile: RemoteFsEntryUi, destinationUri: Uri) {
        enqueueFakeDownload(remoteFile, destinationUri.toString())
    }

    override fun downloadAndShare(remoteFile: RemoteFsEntryUi) {
        enqueueFakeDownload(remoteFile, "cache://${remoteFile.name}")
    }

    private fun enqueueFakeDownload(remoteFile: RemoteFsEntryUi, dest: String) {
        val item = TransferItemUi(
            transferId = UUID.randomUUID().toString(),
            direction = TransferDirectionUi.DOWNLOAD,
            fileName = remoteFile.name,
            localPathOrUri = dest,
            remotePath = remoteFile.path,
            totalBytes = remoteFile.sizeBytes.coerceAtLeast(1024L),
            transferredBytes = remoteFile.sizeBytes.coerceAtLeast(1024L),
            bytesPerSec = 18_400_000L,
            state = TransferPhaseUi.COMPLETED,
            blake3Verified = true,
        )
        _state.update { it.copy(transfers = listOf(item) + it.transfers) }
    }

    override fun cancelTransfer(transferId: String) {
        _state.update { cur ->
            cur.copy(
                transfers = cur.transfers.map {
                    if (it.transferId == transferId) it.copy(state = TransferPhaseUi.CANCELLED) else it
                },
            )
        }
    }

    override fun retryTransfer(transferId: String) {
        _state.update { cur ->
            cur.copy(
                transfers = cur.transfers.map {
                    if (it.transferId == transferId) {
                        it.copy(
                            transferredBytes = it.totalBytes,
                            state = TransferPhaseUi.COMPLETED,
                            blake3Verified = true,
                            errorMessage = null,
                        )
                    } else {
                        it
                    }
                },
            )
        }
    }

    override fun clearCompletedTransfers() {
        _state.update { cur ->
            cur.copy(
                transfers = cur.transfers.filterNot {
                    it.state == TransferPhaseUi.COMPLETED || it.state == TransferPhaseUi.CANCELLED
                },
            )
        }
    }

    override fun dismissMessage() {
        _state.update { it.copy(statusMessage = null, directoryError = null) }
    }

    override fun close() = Unit
}
