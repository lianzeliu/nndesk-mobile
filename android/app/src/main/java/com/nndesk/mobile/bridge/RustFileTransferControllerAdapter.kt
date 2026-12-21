// @author kongweiguang
package com.nndesk.mobile.bridge

import android.net.Uri
import com.nndesk.mobile.bridge.RustCoreMappers.readableError
import com.nndesk.mobile.bridge.RustCoreMappers.resolveAuthKind
import com.nndesk.mobile.bridge.RustCoreMappers.toUiEntry
import com.nndesk.mobile.bridge.RustCoreMappers.toUiTransfer
import com.nndesk.mobile.core.MobileCoreRuntime
import com.nndesk.mobile.core.MobileFileTransferClient
import com.nndesk.mobile.core.MobileFsDirectoryListing
import com.nndesk.mobile.core.MobileToolTarget
import com.nndesk.mobile.core.MobileTransferItem
import com.nndesk.mobile.core.MobileTransferListener
import com.nndesk.mobile.core.MobileTransferState
import com.nndesk.mobile.service.SafUriFileBridge
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/**
 * 直连 Rust `MobileFileTransferClient` + Android SAF 的双向流式文件传输控制器。
 *
 * 确保持久化存储卫生与重试闭环：
 * 1. SAF 上传临时文件在上传完成、取消、失败或控制器关闭时立即从 `cacheDir` 删除；
 * 2. `retryTransfer` 捕获底层返回的新 `newTid` 并原子迁移 `stagedUploads`、`pendingSafOutputs` 与
 *    `pendingShareOutputs` 的键值映射，杜绝旧 ID 悬挂泄漏与下载目标 `Uri` 丢失；
 * 3. 入队或重试注册完映射后立即主动对账一次 `c.listTransfers()`，消除极小文件在注册前秒完成导致的漏删竞态。
 */
internal class RustFileTransferControllerAdapter(
    private val runtime: MobileCoreRuntime,
    private val target: MobileToolTarget,
    peerName: String,
    private val onConnectionFailure: (Throwable) -> Unit = {},
    private val safUriBridge: SafUriFileBridge,
) : FileTransferController, MobileTransferListener {

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val closed = AtomicBoolean(false)

    private data class StagedUploadRecord(
        val sourceUri: Uri,
        val stagedFile: File,
    )

    private val stagedUploads = ConcurrentHashMap<String, StagedUploadRecord>()
    private val pendingSafOutputs = ConcurrentHashMap<String, Pair<File, Uri>>()
    private val pendingShareOutputs = ConcurrentHashMap<String, File>()
    private val retryingIds: MutableSet<String> = ConcurrentHashMap.newKeySet()

    @Volatile
    private var client: MobileFileTransferClient? = null

    private val _state = MutableStateFlow(
        FileTransferUiState(
            peerName = peerName,
            endpointId = target.ticketOrEndpoint,
            loadingDirectory = true,
        ),
    )
    override val state: StateFlow<FileTransferUiState> = _state.asStateFlow()

    init {
        scope.launch {
            runCatching {
                runtime.openFileTransferClient(target, this@RustFileTransferControllerAdapter)
            }.onSuccess { transferClient ->
                if (closed.get()) {
                    runCatching { transferClient.closeClient() }
                    runCatching { transferClient.close() }
                    return@onSuccess
                }
                client = transferClient
                loadListing { transferClient.listRemoteRoots() }
            }.onFailure { err ->
                onConnectionFailure(err)
                _state.update {
                    it.copy(loadingDirectory = false, directoryError = readableError(err))
                }
            }
        }
    }

    override fun navigateToRoots() {
        val c = client ?: return
        loadListing { c.listRemoteRoots() }
    }

    override fun navigateTo(path: String) {
        val c = client ?: return
        loadListing { c.listRemoteDir(path) }
    }

    override fun navigateUp() {
        val parent = _state.value.parentPath
        if (parent.isNullOrEmpty()) navigateToRoots() else navigateTo(parent)
    }

    override fun refreshDirectory() {
        val curPath = _state.value.currentPath
        if (curPath.isEmpty()) navigateToRoots() else navigateTo(curPath)
    }

    override fun createRemoteDirectory(name: String) {
        val c = client ?: return
        val curPath = _state.value.currentPath
        scope.launch {
            runCatching { c.createRemoteDir(curPath, name) }
                .onSuccess {
                    _state.update { it.copy(statusMessage = "已新建文件夹 ${name.trim()}") }
                    refreshDirectory()
                }
                .onFailure { err ->
                    _state.update { it.copy(directoryError = readableError(err)) }
                }
        }
    }

    override fun uploadUris(uris: List<Uri>) {
        val c = client ?: return
        val remoteDir = _state.value.currentPath
        if (remoteDir.isBlank()) {
            _state.update { it.copy(statusMessage = "请先进入具体磁盘或文件夹后再上传文件") }
            return
        }
        scope.launch {
            for (uri in uris) {
                var stagedFile: File? = null
                runCatching {
                    val staged = safUriBridge.stageUploadUri(uri)
                    stagedFile = staged.localFile
                    val tid = c.enqueueUpload(staged.localFile.absolutePath, staged.displayName, remoteDir)
                    stagedUploads[tid] = StagedUploadRecord(sourceUri = uri, stagedFile = staged.localFile)
                    reconcileTransferArtifacts(c.listTransfers())
                }.onFailure { err ->
                    safUriBridge.deleteStagedFile(stagedFile)
                    _state.update { it.copy(statusMessage = "上传准备失败：${readableError(err)}") }
                }
            }
        }
    }

    override fun downloadToUri(remoteFile: RemoteFsEntryUi, destinationUri: Uri) {
        val c = client ?: return
        scope.launch {
            var allocatedTemp: File? = null
            runCatching {
                val tempFile = safUriBridge.prepareDownloadCacheFile(remoteFile.name)
                allocatedTemp = tempFile
                val tid = c.enqueueDownload(remoteFile.path, tempFile.absolutePath)
                pendingSafOutputs[tid] = tempFile to destinationUri
                reconcileTransferArtifacts(c.listTransfers())
            }.onFailure { err ->
                safUriBridge.deleteStagedFile(allocatedTemp)
                _state.update { it.copy(statusMessage = "发起下载失败：${readableError(err)}") }
            }
        }
    }

    override fun downloadAndShare(remoteFile: RemoteFsEntryUi) {
        val c = client ?: return
        scope.launch {
            var allocatedTemp: File? = null
            runCatching {
                val tempFile = safUriBridge.prepareDownloadCacheFile(remoteFile.name)
                allocatedTemp = tempFile
                val tid = c.enqueueDownload(remoteFile.path, tempFile.absolutePath)
                pendingShareOutputs[tid] = tempFile
                reconcileTransferArtifacts(c.listTransfers())
            }.onFailure { err ->
                safUriBridge.deleteStagedFile(allocatedTemp)
                _state.update { it.copy(statusMessage = "发起下载失败：${readableError(err)}") }
            }
        }
    }

    override fun cancelTransfer(transferId: String) {
        pendingSafOutputs[transferId]?.let { (temp, _) -> safUriBridge.deleteStagedFile(temp) }
        pendingShareOutputs[transferId]?.let { temp -> safUriBridge.deleteStagedFile(temp) }
        stagedUploads[transferId]?.let { rec -> safUriBridge.deleteStagedFile(rec.stagedFile) }
        client?.cancelTransfer(transferId)
    }

    override fun retryTransfer(transferId: String) {
        val c = client ?: return
        if (!retryingIds.add(transferId)) return
        scope.launch {
            var resolvedId = transferId
            try {
                stagedUploads[transferId]?.let { rec ->
                    if (!rec.stagedFile.exists()) {
                        safUriBridge.stageUploadUri(rec.sourceUri, targetFileOverride = rec.stagedFile)
                    }
                }
                pendingSafOutputs[transferId]?.first?.parentFile?.let { dir ->
                    if (!dir.exists()) dir.mkdirs()
                }
                pendingShareOutputs[transferId]?.parentFile?.let { dir ->
                    if (!dir.exists()) dir.mkdirs()
                }

                val newTid = c.retryTransfer(transferId)
                resolvedId = newTid
                migrateTrackedTransferKey(oldTransferId = transferId, newTransferId = newTid)
            } catch (err: Throwable) {
                retryingIds.remove(transferId)
                stagedUploads[transferId]?.let { rec -> safUriBridge.deleteStagedFile(rec.stagedFile) }
                _state.update { it.copy(statusMessage = readableError(err)) }
                return@launch
            } finally {
                retryingIds.remove(transferId)
                retryingIds.remove(resolvedId)
            }
            reconcileTransferArtifacts(c.listTransfers())
        }
    }

    override fun clearCompletedTransfers() {
        val activeIds = _state.value.transfers
            .filter { it.state != TransferPhaseUi.COMPLETED && it.state != TransferPhaseUi.CANCELLED }
            .map { it.transferId }
            .toSet()
        for ((tid, rec) in stagedUploads) {
            if (tid !in activeIds) {
                safUriBridge.deleteStagedFile(rec.stagedFile)
                stagedUploads.remove(tid)
            }
        }
        for ((tid, pair) in pendingSafOutputs) {
            if (tid !in activeIds) {
                safUriBridge.deleteStagedFile(pair.first)
                pendingSafOutputs.remove(tid)
            }
        }
        for ((tid, staged) in pendingShareOutputs) {
            if (tid !in activeIds) {
                pendingShareOutputs.remove(tid)
                if (staged.exists() && _state.value.transfers.any { it.transferId == tid && it.state == TransferPhaseUi.CANCELLED }) {
                    safUriBridge.deleteStagedFile(staged)
                }
            }
        }
        client?.clearCompletedTransfers()
    }

    override fun dismissMessage() {
        _state.update { it.copy(statusMessage = null, directoryError = null) }
    }

    override fun close() {
        if (!closed.compareAndSet(false, true)) return
        val c = client
        client = null
        CoroutineScope(Dispatchers.IO).launch {
            runCatching { c?.closeClient() }
            runCatching { c?.close() }
            for ((_, rec) in stagedUploads) {
                safUriBridge.deleteStagedFile(rec.stagedFile)
            }
            stagedUploads.clear()
            for ((_, pair) in pendingSafOutputs) {
                safUriBridge.deleteStagedFile(pair.first)
            }
            pendingSafOutputs.clear()
            pendingShareOutputs.clear()
            retryingIds.clear()
            scope.cancel()
        }
    }

    override fun onTransfersUpdated(items: List<MobileTransferItem>) {
        if (closed.get()) return
        reconcileTransferArtifacts(items)
        _state.update { cur ->
            cur.copy(transfers = items.map { it.toUiTransfer() })
        }
    }

    /**
     * 将重试前旧任务 ID 绑定的上传暂存文件与下载目标 `Uri` 原子迁移至新任务 ID。
     */
    private fun migrateTrackedTransferKey(oldTransferId: String, newTransferId: String) {
        if (oldTransferId == newTransferId) return
        stagedUploads.remove(oldTransferId)?.let { rec ->
            stagedUploads[newTransferId] = rec
        }
        pendingSafOutputs.remove(oldTransferId)?.let { pair ->
            pendingSafOutputs[newTransferId] = pair
        }
        pendingShareOutputs.remove(oldTransferId)?.let { file ->
            pendingShareOutputs[newTransferId] = file
        }
    }

    /**
     * 按最新队列快照清理终态上传暂存文件，并在下载完成通过校验时写回目标 `Uri` 后删除缓存（幂等安全）。
     */
    private fun reconcileTransferArtifacts(items: List<MobileTransferItem>) {
        for (item in items) {
            when (item.state) {
                MobileTransferState.COMPLETED -> {
                    stagedUploads.remove(item.transferId)?.let { rec ->
                        safUriBridge.deleteStagedFile(rec.stagedFile)
                    }
                    if (item.blake3Verified) {
                        pendingSafOutputs.remove(item.transferId)?.let { (staged, destUri) ->
                            scope.launch {
                                try {
                                    safUriBridge.copyFileToSafUri(staged, destUri)
                                    _state.update { it.copy(statusMessage = "已保存并校验通过：${item.fileName}") }
                                } catch (err: Throwable) {
                                    _state.update {
                                        it.copy(statusMessage = "写入手机目标路径失败：${readableError(err)}")
                                    }
                                } finally {
                                    safUriBridge.deleteStagedFile(staged)
                                }
                            }
                        }
                        pendingShareOutputs.remove(item.transferId)?.let { staged ->
                            scope.launch(Dispatchers.Main) {
                                runCatching {
                                    safUriBridge.shareLocalFile(staged, chooserTitle = "分享 ${item.fileName}")
                                }
                            }
                        }
                    }
                }

                MobileTransferState.CANCELLED,
                MobileTransferState.FAILED -> {
                    if (item.transferId in retryingIds) continue
                    // 立即删除磁盘上的暂存文件，但保留 Map 中的源 Uri / 目标 Uri 元数据以供用户点击「重试」
                    stagedUploads[item.transferId]?.let { rec ->
                        safUriBridge.deleteStagedFile(rec.stagedFile)
                    }
                    pendingSafOutputs[item.transferId]?.let { (staged, _) ->
                        safUriBridge.deleteStagedFile(staged)
                    }
                    pendingShareOutputs[item.transferId]?.let { staged ->
                        safUriBridge.deleteStagedFile(staged)
                    }
                }

                else -> Unit
            }
        }
    }

    private fun loadListing(fetcher: suspend () -> MobileFsDirectoryListing) {
        _state.update { it.copy(loadingDirectory = true, directoryError = null) }
        scope.launch {
            runCatching { fetcher() }
                .onSuccess { listing ->
                    _state.update {
                        it.copy(
                            currentPath = listing.path,
                            parentPath = listing.parent,
                            entries = listing.entries.map { e -> e.toUiEntry() },
                            loadingDirectory = false,
                            directoryError = null,
                        )
                    }
                }
                .onFailure { err ->
                    _state.update {
                        it.copy(loadingDirectory = false, directoryError = readableError(err))
                    }
                }
        }
    }
}

/**
 * 构造供文件传输使用的 [MobileToolTarget]，优先复用已建立的远控会话连接，
 * 并完整透传已匹配设备的全部直连地址与单设备 `relayUrl`。
 */
internal fun createMobileToolTarget(
    endpointOrTicket: String,
    pinOrPassword: String,
    activeSession: RustSessionControllerAdapter?,
    devices: List<DeviceCardUi>,
    deviceId: String? = null,
): MobileToolTarget {
    val reuseHandle = if (
        activeSession != null && activeSession.state.value.hasLiveOwnership &&
        activeSession.state.value.endpointId.equals(endpointOrTicket, ignoreCase = true)
    ) {
        activeSession.activeNativeHandleOrNull()
    } else {
        null
    }
    val savedCard = devices.find {
        (deviceId == null || it.deviceId == deviceId) && it.endpointId.equals(endpointOrTicket, ignoreCase = true)
    }
    return MobileToolTarget(
        activeSessionHandle = reuseHandle,
        ticketOrEndpoint = endpointOrTicket.trim(),
        deviceId = savedCard?.deviceId,
        directAddrs = savedCard?.lanAddresses.orEmpty(),
        relayUrl = savedCard?.relayUrl?.trim()?.ifEmpty { null },
        authKind = resolveAuthKind(pinOrPassword),
        credential = pinOrPassword.trim(),
    )
}
