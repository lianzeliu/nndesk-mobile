// @author kongweiguang
package com.nndesk.mobile.bridge

import android.content.Context
import android.os.Build
import android.util.Log
import com.nndesk.mobile.bridge.RustCoreMappers.readableError
import com.nndesk.mobile.bridge.RustCoreMappers.toCoreOs
import com.nndesk.mobile.bridge.RustCoreMappers.toCoreSettings
import com.nndesk.mobile.bridge.RustCoreMappers.toUiAccount
import com.nndesk.mobile.bridge.RustCoreMappers.toUiApp
import com.nndesk.mobile.bridge.RustCoreMappers.toUiCard
import com.nndesk.mobile.bridge.RustCoreMappers.toUiParsed
import com.nndesk.mobile.bridge.RustCoreMappers.toUiRecent
import com.nndesk.mobile.bridge.RustSystemHelpers.executeOneShotPower
import com.nndesk.mobile.bridge.RustSystemHelpers.queryScreenMaxRefreshRate
import com.nndesk.mobile.core.MobileCoreRuntime
import com.nndesk.mobile.core.MobileMasterKeyProvider
import com.nndesk.mobile.core.MobileRuntimeConfig
import com.nndesk.mobile.core.NnDeskNativeBridge
import com.nndesk.mobile.service.ClipboardBridge
import com.nndesk.mobile.service.KeystoreMasterKeyProvider
import com.nndesk.mobile.service.SafUriFileBridge
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/**
 * 生产环境 Rust `MobileCoreRuntime` 后端实现，由 `AndroidConsoleBridge` 自动装配。
 */
class RustMobileCoreBackend(
    private val appContext: Context,
    private val keystoreProvider: KeystoreMasterKeyProvider,
    private val clipboardBridge: ClipboardBridge,
    private val safUriBridge: SafUriFileBridge,
    private val deviceCredentials: DeviceCredentialCache = DeviceCredentialCache(),
) : MobileRuntimeBackend {

    private var ownershipJob: Job? = null
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val runtime: MobileCoreRuntime

    @Volatile
    private var activeSession: RustSessionControllerAdapter? = null

    private val _state: MutableStateFlow<ConsoleUiState>
    override val state: StateFlow<ConsoleUiState>
    private val accountCoordinator: RustAccountCoordinator

    init {
        NnDeskNativeBridge.ensureInitialized(appContext)

        val foreignKeyProvider = object : MobileMasterKeyProvider {
            override fun loadMasterKey(): ByteArray? = keystoreProvider.loadMasterKey()
            override fun storeMasterKey(key: ByteArray) { keystoreProvider.storeMasterKey(key) }
            override fun deleteMasterKey() { keystoreProvider.deleteMasterKey() }
        }
        val friendlyDeviceName = "${Build.MANUFACTURER} ${Build.MODEL}".trim().ifEmpty { "nnDesk Android" }
        runtime = MobileCoreRuntime.create(
            config = MobileRuntimeConfig(
                filesDir = appContext.filesDir.absolutePath,
                cacheDir = appContext.cacheDir.absolutePath,
                deviceName = friendlyDeviceName,
            ),
            keyProvider = foreignKeyProvider,
        )
        _state = MutableStateFlow(ConsoleUiState(localEndpointId = runtime.localEndpointId()))
        state = _state.asStateFlow()
        accountCoordinator = RustAccountCoordinator(
            runtime = runtime,
            scope = scope,
            state = _state,
            reloadSnapshot = ::reloadSnapshotFromCore,
            emitBanner = ::emitBanner,
        )
        reloadSnapshotFromCore(autoSelectFirstOnline = true)
        if (runtime.accountSnapshot().signedIn) {
            refreshDevices()
        }
    }

    override fun syncPreferences(preferences: MobilePreferencesUi) {
        scope.launch {
            runCatching {
                val friendlyName = "${Build.MANUFACTURER} ${Build.MODEL}".trim().ifEmpty { "nnDesk Android" }
                runtime.saveSettings(preferences.toCoreSettings(friendlyName))
            }
        }
    }

    override fun onNetworkChanged() {
        scope.launch {
            runCatching { runtime.notifyNetworkChanged() }
            reloadSnapshotFromCore(autoSelectFirstOnline = false)
        }
    }

    override fun refreshDevices() {
        _state.update { it.copy(refreshingDevices = true) }
        scope.launch {
            if (runtime.accountSnapshot().signedIn) {
                runCatching { runtime.syncAccountDevices() }
            }
            reloadSnapshotFromCore(autoSelectFirstOnline = false)
            _state.update { it.copy(refreshingDevices = false) }
        }
    }

    override fun renameDevice(deviceId: String, newName: String) {
        scope.launch {
            runCatching { runtime.renameDevice(deviceId, newName) }
                .onSuccess {
                    reloadSnapshotFromCore(autoSelectFirstOnline = false)
                    emitBanner("已重命名电脑", isError = false)
                }
                .onFailure { emitBanner(readableError(it), isError = true) }
        }
    }

    override fun setDeviceFavorite(deviceId: String, favorite: Boolean) {
        scope.launch {
            runCatching { runtime.setDeviceFavorite(deviceId, favorite) }
                .onSuccess { reloadSnapshotFromCore(autoSelectFirstOnline = false) }
                .onFailure { emitBanner(readableError(it), isError = true) }
        }
    }

    override fun configureDeviceWol(
        deviceId: String,
        macAddress: String,
        broadcastAddr: String,
        port: Int,
    ) {
        scope.launch {
            val macOpt = macAddress.trim().ifEmpty { null }
            val bcastOpt = broadcastAddr.trim().ifEmpty { null }
            runCatching { runtime.configureDeviceWol(deviceId, macOpt, bcastOpt, port) }
                .onSuccess {
                    reloadSnapshotFromCore(autoSelectFirstOnline = false)
                    emitBanner("已保存远程开机物理地址", isError = false)
                }
                .onFailure { emitBanner(readableError(it), isError = true) }
        }
    }

    override fun wakeDevice(deviceId: String) {
        scope.launch {
            runCatching { runtime.wakeDevice(deviceId) }
                .onSuccess { emitBanner("已发送 WoL 唤醒指令，等待电脑上线…", isError = false) }
                .onFailure { emitBanner(readableError(it), isError = true) }
        }
    }

    /** 与详情页共用端点归属判定，避免删除正在连接的设备。 */
    override fun deleteDevice(deviceId: String) {
        val current = knownDevices().find { it.deviceId == deviceId }
        if (current?.ownsSession(activeSession?.state?.value?.takeIf { it.hasLiveOwnership }?.endpointId) == true) {
            emitBanner("正在远控该电脑，请先断开连接后再删除", isError = true)
            return
        }
        scope.launch {
            runCatching { runtime.deleteDevice(deviceId) }
                .onSuccess {
                    reloadSnapshotFromCore(autoSelectFirstOnline = true)
                    emitBanner("已移除设备", isError = false)
                }
                .onFailure { emitBanner(readableError(it), isError = true) }
        }
    }

    override fun triggerRemotePower(device: DeviceCardUi, command: RemotePowerCommand, pinOrPassword: String) {
        val live = activeSession
        if (live != null && live.state.value.hasLiveOwnership && live.state.value.endpointId.equals(device.endpointId, ignoreCase = true)) {
            live.sendPowerCommand(command)
            return
        }
        scope.launch {
            runCatching {
                executeOneShotPower(runtime, device, command, pinOrPassword)
                emitBanner("已向「${device.name}」发送电源指令", isError = false)
            }.onFailure {
                deviceCredentials.rejected(device.deviceId, device.endpointId, pinOrPassword, it)
                emitBanner(readableError(it), isError = true)
            }
        }
    }

    override fun parseAssistInput(rawText: String): ParsedAssistInputUi {
        val coreParsed = runCatching { runtime.parseAssistInput(rawText).toUiParsed() }
            .getOrElse { return AssistTicketParser.parse(rawText) }
        if (coreParsed.pin.isNotEmpty()) return coreParsed
        val fallbackPin = AssistTicketParser.parse(rawText).pin
        return if (fallbackPin.isNotEmpty()) coreParsed.copy(pin = fallbackPin) else coreParsed
    }

    override fun toggleRecentPeerFavorite(endpointId: String) {
        val cur = _state.value.recentPeers.find { it.endpointId == endpointId } ?: return
        scope.launch {
            runCatching {
                runtime.saveRecentPeer(
                    endpointId = cur.endpointId,
                    displayName = cur.displayName,
                    ticketOrId = cur.ticketOrId,
                    os = cur.os.toCoreOs(),
                    starred = !cur.favorite,
                )
                reloadSnapshotFromCore(autoSelectFirstOnline = false)
            }
        }
    }

    override fun removeRecentPeer(endpointId: String) {
        scope.launch {
            runCatching {
                runtime.removeRecentPeer(endpointId)
                reloadSnapshotFromCore(autoSelectFirstOnline = false)
            }
        }
    }

    override fun clearRecentPeers() {
        scope.launch {
            runCatching {
                runtime.clearRecentPeers()
                reloadSnapshotFromCore(autoSelectFirstOnline = false)
                emitBanner("已清空最近连接记录", isError = false)
            }
        }
    }

    override fun probeServer(serverUrl: String) =
        accountCoordinator.probeServer(serverUrl)

    override fun loginAccount(serverUrl: String, username: String, password: String) =
        accountCoordinator.loginAccount(serverUrl, username, password)

    override fun registerAccount(
        serverUrl: String,
        username: String,
        password: String,
        inviteCode: String?,
    ) = accountCoordinator.registerAccount(serverUrl, username, password, inviteCode)

    override fun syncAccountDevices() =
        accountCoordinator.syncAccountDevices()

    override fun logoutAccount() =
        accountCoordinator.logoutAccount()

    override fun exportDiagnosticLogs(): String = runtime.exportDiagnosticLogs()

    override fun openRemoteSession(
        params: ConnectSessionParams,
        preferences: MobilePreferencesUi,
        onSessionActiveChanged: (active: Boolean, peerName: String?, micActive: Boolean) -> Unit,
    ): RemoteSessionController {
        val existing = activeSession
        if (
            existing != null && existing.state.value.hasLiveOwnership &&
            existing.state.value.endpointId.equals(params.targetTicketOrEndpoint, ignoreCase = true)
        ) {
            params.initialMode?.let { existing.setInteractionMode(it) }
            params.initialLaunchApp?.let { existing.launchRemoteApp(it) }
            return existing
        }
        existing?.disconnect()

        val allKnownDevices = _state.value.devices
        val savedCard = params.deviceId?.let { id -> allKnownDevices.find { it.deviceId == id } }
            ?: allKnownDevices.find { it.endpointId.equals(params.targetTicketOrEndpoint, ignoreCase = true) }
        val peerLabel = params.displayNameHint
            ?: savedCard?.name
            ?: shortenEndpointId(params.targetTicketOrEndpoint)
        val maxHz = queryScreenMaxRefreshRate(appContext)
        val req = buildMobileConnectRequest(
            params = params,
            matchedCard = savedCard,
            preferences = preferences,
            maxScreenFps = maxHz,
        )

        val controller = RustSessionControllerAdapter(
            runtime = runtime,
            connectRequest = req,
            initialDisplayName = peerLabel,
            initialDeviceId = req.deviceId,
            defaultLandscape = preferences.defaultLandscape,
            initialLaunchApp = params.initialLaunchApp,
            clipboardBridge = clipboardBridge,
            onForegroundStateChanged = onSessionActiveChanged,
            onConnectionFailure = { deviceCredentials.rejected(savedCard?.deviceId, savedCard?.endpointId.orEmpty(), params.pinOrPassword, it) },
            onSessionClosed = { closedCtrl ->
                if (activeSession === closedCtrl) {
                    ownershipJob?.cancel()
                    activeSession = null
                    _state.update { it.copy(activeSessionPeerName = null, activeSessionEndpointId = null) }
                    reloadSnapshotFromCore(autoSelectFirstOnline = false)
                }
            },
        )
        ownershipJob?.cancel()
        activeSession = controller
        ownershipJob = scope.launch {
            controller.state.map { if (it.hasLiveOwnership) it.endpointId to it.peerName else null }
                .distinctUntilChanged().collect { owner ->
                    _state.update { if (activeSession !== controller) it else it.copy(activeSessionEndpointId = owner?.first, activeSessionPeerName = owner?.second) }
                }
        }
        reloadSnapshotFromCore(autoSelectFirstOnline = false)
        return controller
    }

    override fun activeSessionController(): RemoteSessionController? = activeSession

    override fun openFileTransfer(
        endpointOrTicket: String,
        peerName: String,
        pinOrPassword: String,
        deviceId: String?,
    ): FileTransferController =
        RustFileTransferControllerAdapter(
            runtime = runtime,
            target = createMobileToolTarget(endpointOrTicket, pinOrPassword, activeSession, knownDevices(), deviceId),
            peerName = peerName,
            onConnectionFailure = { deviceCredentials.rejected(deviceId, endpointOrTicket, pinOrPassword, it) },
            safUriBridge = safUriBridge,
        )

    override fun openPortForward(
        endpointOrTicket: String,
        peerName: String,
        pinOrPassword: String,
        deviceId: String?,
    ): PortForwardController =
        RustPortForwardControllerAdapter(
            appContext = appContext,
            runtime = runtime,
            target = createMobileToolTarget(endpointOrTicket, pinOrPassword, activeSession, knownDevices(), deviceId),
            peerName = peerName,
            onConnectionFailure = { deviceCredentials.rejected(deviceId, endpointOrTicket, pinOrPassword, it) },
            clipboardBridge = clipboardBridge,
        )

    /** 与工具共用可达门禁，失败只撤销此次提交的凭据。 */
    override fun refreshRemoteApps(device: DeviceCardUi, pinOrPassword: String) = refreshDeviceCatalog(
        scope, _state, device,
        fetch = {
            val target = createMobileToolTarget(device.endpointId, pinOrPassword, activeSession, knownDevices(), device.deviceId)
            runtime.listRemoteAppsV2(target).map { it.toUiApp() }
        },
        onFailure = { deviceCredentials.rejected(device.deviceId, device.endpointId, pinOrPassword, it) },
    )

    override fun runLocalLinkDiagnosis() {
        if (_state.value.localLinkDiagnosing) return
        _state.update { it.copy(localLinkDiagnosing = true) }
        scope.launch {
            val liveHandle = activeSession?.takeIf { it.state.value.phase == SessionLifecyclePhase.STREAMING }
                ?.activeNativeHandleOrNull()?.takeIf { it != 0L }
            runCatching {
                val raw = liveHandle?.let { runCatching { runtime.diagnoseSessionLink(it) }.getOrNull() }
                    ?: runtime.diagnoseLocalLink()
                raw.toUiDiagnosis()
            }.onSuccess { diag ->
                _state.update { it.copy(localLinkDiagnosis = diag, localLinkDiagnosing = false) }
            }.onFailure { err ->
                _state.update { it.copy(localLinkDiagnosing = false, bannerMessage = "网络体检失败：${readableError(err)}", bannerIsError = true) }
            }
        }
    }

    override fun disconnectAllSessions(reason: String) {
        activeSession?.disconnect()
        ownershipJob?.cancel()
        activeSession = null
        _state.update { it.copy(activeSessionPeerName = null, activeSessionEndpointId = null) }
        scope.launch {
            runCatching { runtime.disconnectAllSessions(reason) }
            reloadSnapshotFromCore(autoSelectFirstOnline = false)
        }
    }

    private fun knownDevices(): List<DeviceCardUi> = _state.value.devices

    /** 列表读取可能跨过连接或断开事件，发布时再次读取本机连接归属。 */
    private fun reloadSnapshotFromCore(autoSelectFirstOnline: Boolean) {
        scope.launch {
            runCatching {
                val activeEp = activeSession?.state?.value?.takeIf { it.hasLiveOwnership }?.endpointId
                val allCards = runtime.listDevices().map { it.toUiCard(activeEp) }
                val recents = runtime.listRecentPeers().map { it.toUiRecent() }
                val acct = runtime.accountSnapshot()

                _state.update { cur ->
                    val liveSession = activeSession?.state?.value?.takeIf { it.hasLiveOwnership }
                    val nextExpanded = if (
                        autoSelectFirstOnline ||
                        cur.expandedDeviceId == null ||
                        allCards.none { it.deviceId == cur.expandedDeviceId }
                    ) {
                        allCards.firstOrNull { it.reachability == DeviceReachability.ONLINE }?.deviceId
                            ?: allCards.firstOrNull()?.deviceId
                    } else {
                        cur.expandedDeviceId
                    }
                    cur.copy(
                        localEndpointId = runtime.localEndpointId(),
                        devices = allCards,
                        recentPeers = recents,
                        expandedDeviceId = nextExpanded,
                        activeSessionPeerName = liveSession?.peerName,
                        activeSessionEndpointId = liveSession?.endpointId,
                        refreshingDevices = false,
                        account = acct.toUiAccount(cur.account),
                    )
                }
            }.onFailure { err ->
                Log.e("NnDeskCore", "reloadSnapshotFromCore failed", err)
                _state.update {
                    it.copy(
                        refreshingDevices = false,
                        bannerMessage = "同步本地设备与账号状态失败：${readableError(err)}",
                        bannerIsError = true,
                    )
                }
            }
        }
    }

    private fun emitBanner(message: String, isError: Boolean) {
        _state.update { it.copy(bannerMessage = message, bannerIsError = isError) }
    }
}
