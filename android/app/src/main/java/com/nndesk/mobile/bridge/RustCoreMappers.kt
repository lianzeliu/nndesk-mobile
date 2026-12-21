// @author kongweiguang
package com.nndesk.mobile.bridge

import com.nndesk.mobile.core.MobileAccountSnapshot
import com.nndesk.mobile.core.MobileAuthKind
import com.nndesk.mobile.core.MobileCursorSnapshot
import com.nndesk.mobile.core.MobileDeviceItem
import com.nndesk.mobile.core.MobileDeviceOs
import com.nndesk.mobile.core.MobileDeviceStatus
import com.nndesk.mobile.core.MobileDiscoverySource
import com.nndesk.mobile.core.MobileDisplayItem
import com.nndesk.mobile.core.MobileException
import com.nndesk.mobile.core.MobileFsEntry
import com.nndesk.mobile.core.MobileFsEntryKind
import com.nndesk.mobile.core.MobileInteractionMode
import com.nndesk.mobile.core.MobileLocalPortCheck
import com.nndesk.mobile.core.MobileMouseButton
import com.nndesk.mobile.core.MobileParsedAssistInput
import com.nndesk.mobile.core.MobilePortForwardTunnel
import com.nndesk.mobile.core.MobilePortTunnelState
import com.nndesk.mobile.core.MobilePowerAction
import com.nndesk.mobile.core.MobileQualityPreset
import com.nndesk.mobile.core.MobileRecentPeer
import com.nndesk.mobile.core.MobileRelayMode
import com.nndesk.mobile.core.MobileRemoteAppItem
import com.nndesk.mobile.core.MobileSessionPhase
import com.nndesk.mobile.core.MobileSessionSnapshot
import com.nndesk.mobile.core.MobileSettings
import com.nndesk.mobile.core.MobileThemeMode
import com.nndesk.mobile.core.MobileTransferDirection
import com.nndesk.mobile.core.MobileTransferItem
import com.nndesk.mobile.core.MobileTransferState
import com.nndesk.mobile.core.MobileTransportPath
import com.nndesk.mobile.theme.NnDeskThemeMode

/**
 * Rust UniFFI `com.nndesk.mobile.core` 与 Android UI `bridge` 模型之间的纯函数映射器。
 */
internal object RustCoreMappers {

    /**
     * 提取 `MobileException` 内部干净的可读中文错误原因，避免展示 UniFFI 默认 `reason=...` 前缀。
     */
    fun readableError(err: Throwable): String =
        when (err) {
            is MobileException.InvalidArgument -> err.reason
            is MobileException.AuthFailed -> err.reason
            is MobileException.PermissionDenied -> err.reason
            is MobileException.NotFound -> err.reason
            is MobileException.Conflict -> err.reason
            is MobileException.Network -> err.reason
            is MobileException.Protocol -> err.reason
            is MobileException.Storage -> err.reason
            is MobileException.Media -> err.reason
            is MobileException.Timeout -> err.reason
            is MobileException.Cancelled -> err.reason
            is MobileException.Unsupported -> err.reason
            is MobileException.Internal -> err.reason
            else -> err.message?.ifBlank { null } ?: "操作发生未知异常"
        }

    /**
     * 根据用户输入凭据推导握手鉴权类型：空凭据走同账号/已配对公钥免密，6 位纯数字走临时 PIN，其余走无人值守密码。
     */
    fun resolveAuthKind(credential: String): MobileAuthKind {
        val trimmed = credential.trim()
        return when {
            trimmed.isEmpty() -> MobileAuthKind.TRUSTED_PEER
            trimmed.length == 6 && trimmed.all(Char::isDigit) -> MobileAuthKind.TEMPORARY_PIN
            else -> MobileAuthKind.UNATTENDED_PASSWORD
        }
    }

    fun MobileDeviceOs.toUiOs(): DeviceOsKind =
        when (this) {
            MobileDeviceOs.WINDOWS -> DeviceOsKind.WINDOWS
            MobileDeviceOs.MAC_OS -> DeviceOsKind.MACOS
            MobileDeviceOs.LINUX -> DeviceOsKind.LINUX
            MobileDeviceOs.UNKNOWN -> DeviceOsKind.UNKNOWN
        }

    fun DeviceOsKind.toCoreOs(): MobileDeviceOs =
        when (this) {
            DeviceOsKind.WINDOWS -> MobileDeviceOs.WINDOWS
            DeviceOsKind.MACOS -> MobileDeviceOs.MAC_OS
            DeviceOsKind.LINUX -> MobileDeviceOs.LINUX
            DeviceOsKind.UNKNOWN -> MobileDeviceOs.UNKNOWN
        }

    /**
     * 将内核设备条目映射为主控台设备卡片，完整保留全部候选直连地址（`lanAddresses`）、单设备 `relayUrl` 与同账号免密标记。
     *
     * 设计原因：避免此前只取 `firstOrNull()` 丢弃多网卡或公网候选地址及中继提示导致跨网建连退化。
     */
    fun MobileDeviceItem.toUiCard(activeEndpointId: String?): DeviceCardUi =
        DeviceCardUi(
            deviceId = deviceId,
            endpointId = endpointId,
            name = name,
            os = os.toUiOs(),
            reachability = when (status) {
                MobileDeviceStatus.ONLINE -> DeviceReachability.ONLINE
                MobileDeviceStatus.OFFLINE -> DeviceReachability.OFFLINE
                MobileDeviceStatus.BUSY -> DeviceReachability.BUSY
            },
            favorite = favorite,
            discoverySource = when (discoverySource) {
                MobileDiscoverySource.SAVED ->
                    if (sameAccountTrusted) DiscoverySourceUi.ACCOUNT_SYNC else DiscoverySourceUi.SAVED
                MobileDiscoverySource.QUICK_ASSIST -> DiscoverySourceUi.QUICK_ASSIST
            },
            lanAddresses = lanAddresses.map(String::trim).filter(String::isNotEmpty),
            relayUrl = relayUrl?.trim()?.ifEmpty { null },
            sameAccountTrusted = sameAccountTrusted,
            macAddress = wolMac,
            broadcastAddr = wolBroadcast,
            wolPort = wolPort ?: 9,
            lastSeenEpochSecs = lastSeenUnixSecs,
            activeSessionOpen = activeEndpointId != null && activeEndpointId.equals(endpointId, ignoreCase = true),
        )

    fun MobileRecentPeer.toUiRecent(): RecentPeerUi =
        RecentPeerUi(
            endpointId = endpointId,
            displayName = displayName,
            ticketOrId = ticketOrId,
            os = os.toUiOs(),
            favorite = starred,
            lastConnectedEpochSecs = lastConnectedUnixSecs,
        )

    fun MobileParsedAssistInput.toUiParsed(): ParsedAssistInputUi =
        ParsedAssistInputUi(
            targetTicketOrEndpoint = normalizedTicket ?: endpointId.orEmpty(),
            endpointId = endpointId,
            pin = extractedPin.orEmpty(),
            deviceHint = deviceName,
            osHint = os.toUiOs(),
            validTarget = valid,
        )

    fun MobileAccountSnapshot.toUiAccount(prev: AccountStateUi): AccountStateUi =
        prev.copy(
            loggedIn = signedIn,
            serverUrl = serverUrl.ifBlank { prev.serverUrl },
            username = username.orEmpty(),
            syncedDeviceCount = syncedHostCount,
            syncSummary = syncSummary,
            lastSyncEpochSecs = lastSyncedUnixSecs,
            authenticating = false,
            syncing = false,
            errorMessage = null,
        )

    fun SessionInteractionMode.toCoreMode(): MobileInteractionMode =
        when (this) {
            SessionInteractionMode.POINTER -> MobileInteractionMode.MOUSE_POINTER
            SessionInteractionMode.TOUCH -> MobileInteractionMode.DIRECT_TOUCH
            SessionInteractionMode.SCROLL -> MobileInteractionMode.TOUCH_SCROLL
            SessionInteractionMode.VIEW_ONLY -> MobileInteractionMode.VIEW_ONLY
        }

    fun MobileInteractionMode.toUiMode(): SessionInteractionMode =
        when (this) {
            MobileInteractionMode.MOUSE_POINTER -> SessionInteractionMode.POINTER
            MobileInteractionMode.DIRECT_TOUCH -> SessionInteractionMode.TOUCH
            MobileInteractionMode.TOUCH_SCROLL -> SessionInteractionMode.SCROLL
            MobileInteractionMode.VIEW_ONLY -> SessionInteractionMode.VIEW_ONLY
        }

    fun StreamQualityTier.toCorePreset(): MobileQualityPreset =
        when (this) {
            StreamQualityTier.AUTO -> MobileQualityPreset.AUTO
            StreamQualityTier.ULTRA -> MobileQualityPreset.ULTRA
            StreamQualityTier.HD -> MobileQualityPreset.HIGH
            StreamQualityTier.SMOOTH -> MobileQualityPreset.SMOOTH
        }

    fun MobileQualityPreset.toUiTier(): StreamQualityTier =
        when (this) {
            MobileQualityPreset.AUTO -> StreamQualityTier.AUTO
            MobileQualityPreset.ULTRA -> StreamQualityTier.ULTRA
            MobileQualityPreset.HIGH -> StreamQualityTier.HD
            MobileQualityPreset.SMOOTH -> StreamQualityTier.SMOOTH
        }

    fun RemoteMouseButton.toCoreButton(): MobileMouseButton =
        when (this) {
            RemoteMouseButton.LEFT -> MobileMouseButton.LEFT
            RemoteMouseButton.RIGHT -> MobileMouseButton.RIGHT
            RemoteMouseButton.MIDDLE -> MobileMouseButton.MIDDLE
            RemoteMouseButton.BACK -> MobileMouseButton.BACK
            RemoteMouseButton.FORWARD -> MobileMouseButton.FORWARD
        }

    fun RemotePowerCommand.toCorePower(): MobilePowerAction =
        when (this) {
            RemotePowerCommand.LOCK_SCREEN -> MobilePowerAction.LOCK_SCREEN
            RemotePowerCommand.SIGN_OUT -> MobilePowerAction.SIGN_OUT
            RemotePowerCommand.RESTART -> MobilePowerAction.RESTART
            RemotePowerCommand.SHUTDOWN -> MobilePowerAction.SHUTDOWN
            RemotePowerCommand.SEND_CTRL_ALT_DEL -> MobilePowerAction.SEND_CTRL_ALT_DEL
        }

    fun MobilePreferencesUi.toCoreSettings(deviceName: String): MobileSettings =
        MobileSettings(
            deviceName = deviceName,
            themeMode = when (themeMode) {
                NnDeskThemeMode.LIGHT -> MobileThemeMode.LIGHT
                NnDeskThemeMode.DARK -> MobileThemeMode.DARK
                NnDeskThemeMode.SYSTEM -> MobileThemeMode.SYSTEM
            },
            defaultInteractionMode = defaultInteractionMode.toCoreMode(),
            defaultQualityPreset = MobileQualityPreset.AUTO,
            defaultTargetFps = 60,
            defaultLandscape = defaultLandscape,
            audioEnabled = defaultAudioEnabled,
            clipboardSyncEnabled = true,
            autoReadClipboardAssist = autoReadClipboardTicket,
            relayMode = MobileRelayMode.CUSTOM_SERVER,
            customRelayUrls = customRelayUrl.trim().takeIf { it.isNotEmpty() }?.let(::listOf).orEmpty(),
            accessKey = accessKey.trim(),
        )

    fun MobileSessionSnapshot.mergeIntoUiState(
        prev: RemoteSessionUiState,
    ): RemoteSessionUiState {
        val uiDisplays = displays.map { it.toUiDisplay() }.ifEmpty { prev.displays }
        return prev.copy(
            sessionId = sessionId,
            endpointId = targetEndpoint,
            peerName = remoteHostName.ifBlank { prev.peerName },
            peerOs = remoteOs.toUiOs(),
            phase = when (phase) {
                MobileSessionPhase.IDLE -> SessionLifecyclePhase.IDLE
                MobileSessionPhase.CONNECTING -> SessionLifecyclePhase.CONNECTING_TRANSPORT
                MobileSessionPhase.AUTHENTICATING -> SessionLifecyclePhase.AUTHENTICATING
                MobileSessionPhase.NEGOTIATING -> SessionLifecyclePhase.NEGOTIATING_STREAM
                MobileSessionPhase.STREAMING -> SessionLifecyclePhase.STREAMING
                MobileSessionPhase.RECONNECTING -> SessionLifecyclePhase.RECONNECTING
                MobileSessionPhase.DISCONNECTING -> SessionLifecyclePhase.DISCONNECTING
                MobileSessionPhase.CLOSED -> SessionLifecyclePhase.CLOSED
                MobileSessionPhase.FAILED -> SessionLifecyclePhase.FAILED
            },
            reconnectAttempt = reconnectAttempt,
            grantedFullControl = grantedFullControl,
            interactionMode = if (!grantedFullControl) SessionInteractionMode.VIEW_ONLY else interactionMode.toUiMode(),
            qualityTier = qualityPreset.toUiTier(),
            targetFps = targetFps,
            forceRelay = forceRelay,
            displays = uiDisplays,
            activeDisplayId = activeDisplayId,
            phoneAspectVirtualDisplayEnabled = adaptiveDisplayEnabled,
            videoWidth = videoWidth.coerceAtLeast(1),
            videoHeight = videoHeight.coerceAtLeast(1),
            localAudioMuted = localAudioMuted,
            micPassthroughEnabled = micPassthroughEnabled,
            hostAudioMuted = hostAudioMuted,
            privacyScreenEnabled = privacyCurtainEnabled,
            lockOnDisconnectEnabled = autoLockOnDisconnect,
            telemetry = SessionTelemetryUi(
                path = when (telemetry.pathKind) {
                    MobileTransportPath.CONNECTING -> TransportPathUi.CONNECTING
                    MobileTransportPath.DIRECT_LAN -> TransportPathUi.DIRECT_LAN
                    MobileTransportPath.DIRECT_WAN -> TransportPathUi.DIRECT_WAN
                    MobileTransportPath.RELAY -> TransportPathUi.RELAY
                },
                rttMs = telemetry.rttMs,
                fps = telemetry.fps,
                bitrateKbps = telemetry.bitrateKbps,
                frameDelayMs = telemetry.frameDelayMs,
                packetLossPct = telemetry.packetLossPct,
                width = videoWidth.coerceAtLeast(1),
                height = videoHeight.coerceAtLeast(1),
                codecLabel = telemetry.codecName,
                hwAccelerated = telemetry.hwAccelerated,
                jitterMs = telemetry.jitterMs,
                txBitrateKbps = telemetry.txBitrateKbps,
                hostHwEncode = telemetry.hostHwEncode,
                captureBackend = telemetry.captureBackend,
            ),
            mobileWindowFitEnabled = mobileWindowFitEnabled,
            mobileWindowFitActive = mobileWindowFitActive,
            mobileWindowFitUserOverridden = mobileWindowFitUserOverridden,
            mobileWindowFitDetail = mobileWindowFitDetail,
            remoteFontZoomSteps = remoteFontZoomSteps,
            capabilities = HostCapabilityUi(
                supportsVirtualDisplay = capabilities.supportsVirtualDisplay,
                supportsPrivacyScreen = capabilities.supportsPrivacyScreen,
                supportsHostMute = capabilities.supportsHostMute,
                supportsCtrlAltDel = capabilities.supportsCtrlAltDel,
                supportsMicPassthrough = capabilities.supportsMicPassthrough,
                supportsDpiScale = capabilities.supportsDisplayScaleSwitch,
                supportsMobileViewportFit = capabilities.supportsMobileViewportFit,
                missingPermissions = capabilities.missingPermissions,
            ),
            bannerMessage = adjustmentReasons.firstOrNull() ?: prev.bannerMessage,
            errorMessage = lastError ?: prev.errorMessage,
        )
    }

    private fun MobileDisplayItem.toUiDisplay(): RemoteDisplayInfo =
        RemoteDisplayInfo(
            id = id,
            name = name,
            modelName = modelName,
            width = width,
            height = height,
            refreshHz = refreshHz,
            isPrimary = isPrimary,
            isVirtual = isVirtual,
            dpiScalePercent = dpiScalePercent,
        )

    fun MobileCursorSnapshot.mergeIntoCursor(prev: RemoteCursorState): RemoteCursorState =
        prev.copy(
            shapeId = shapeId,
            visible = visible,
            width = width,
            height = height,
            hotspotX = hotspotX,
            hotspotY = hotspotY,
            rgbaBytes = rgbaPixels,
        )

    fun MobileFsEntry.toUiEntry(): RemoteFsEntryUi =
        RemoteFsEntryUi(
            name = name,
            path = path,
            kind = when (kind) {
                MobileFsEntryKind.DRIVE -> RemoteEntryKind.DRIVE
                MobileFsEntryKind.DIRECTORY -> RemoteEntryKind.DIRECTORY
                MobileFsEntryKind.FILE -> RemoteEntryKind.FILE
            },
            sizeBytes = sizeBytes,
            modifiedUnixSecs = modifiedUnixSecs,
        )

    fun MobileTransferItem.toUiTransfer(): TransferItemUi =
        TransferItemUi(
            transferId = transferId,
            direction = when (direction) {
                MobileTransferDirection.UPLOAD -> TransferDirectionUi.UPLOAD
                MobileTransferDirection.DOWNLOAD -> TransferDirectionUi.DOWNLOAD
            },
            fileName = fileName,
            localPathOrUri = localPath,
            remotePath = remotePath,
            totalBytes = totalBytes,
            transferredBytes = transferredBytes,
            bytesPerSec = bytesPerSec,
            state = when (state) {
                MobileTransferState.QUEUED -> TransferPhaseUi.QUEUED
                MobileTransferState.IN_PROGRESS -> TransferPhaseUi.IN_PROGRESS
                MobileTransferState.PAUSED -> TransferPhaseUi.PAUSED
                MobileTransferState.VERIFYING -> TransferPhaseUi.VERIFYING
                MobileTransferState.COMPLETED -> TransferPhaseUi.COMPLETED
                MobileTransferState.CANCELLED -> TransferPhaseUi.CANCELLED
                MobileTransferState.FAILED -> TransferPhaseUi.FAILED
            },
            blake3Hex = blake3Hex,
            blake3Verified = blake3Verified,
            errorMessage = errorMessage,
        )

    fun MobileRemoteAppItem.toUiApp(): RemoteAppItemUi =
        RemoteAppItemUi(
            name = name,
            executablePath = executablePath,
            iconKey = iconKey,
            args = args,
            isCustom = false,
            englishName = englishName,
            isRunning = isRunning,
            windowTitles = windowTitles,
        )

    fun RemoteAppItemUi.toCoreApp(): MobileRemoteAppItem =
        MobileRemoteAppItem(
            name = name,
            executablePath = executablePath,
            iconKey = iconKey,
            args = args,
            englishName = englishName,
            isRunning = isRunning,
            windowTitles = windowTitles,
        )

    fun MobileLocalPortCheck.toUiCheck(): LocalPortCheckUi =
        LocalPortCheckUi(
            requestedPort = requestedPort,
            available = available,
            suggestedPort = suggestedPort,
            reason = reason,
        )

    fun MobilePortForwardTunnel.toUiTunnel(): PortForwardTunnelUi =
        PortForwardTunnelUi(
            ruleId = ruleId,
            name = name,
            bindHost = bindHost,
            localPort = localPort,
            remoteHost = remoteHost,
            remotePort = remotePort,
            enabled = enabled,
            state = when (state) {
                MobilePortTunnelState.STARTING -> PortTunnelStateUi.STARTING
                MobilePortTunnelState.LISTENING -> PortTunnelStateUi.LISTENING
                MobilePortTunnelState.STOPPED -> PortTunnelStateUi.STOPPED
                MobilePortTunnelState.ERROR -> PortTunnelStateUi.ERROR
            },
            activeConnections = activeConnections,
            totalConnections = totalConnections,
            bytesTx = bytesTx,
            bytesRx = bytesRx,
            localUrlHint = localUrlHint,
            lastError = lastError,
        )
}
