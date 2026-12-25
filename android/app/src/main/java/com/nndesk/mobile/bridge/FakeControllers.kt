// @author kongweiguang
package com.nndesk.mobile.bridge

import android.view.Surface
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

/**
 * 内存可交互远程桌面会话控制器实现，供 Compose `@Preview` 与兄弟模块 JVM 单元测试直接驱动。
 */
class FakeRemoteSessionController(
    initialState: RemoteSessionUiState = RemoteSessionUiState(
        endpointId = "75181fff98ab45ef0ac4",
        peerName = "bwy-workstation",
        peerOs = DeviceOsKind.WINDOWS,
        phase = SessionLifecyclePhase.STREAMING,
        connectedElapsedSecs = 72L,
        displays = listOf(
            RemoteDisplayInfo(
                id = 0,
                name = "显示屏 1",
                modelName = "Q27G2G3R4B",
                width = 2560,
                height = 1440,
                refreshHz = 144,
                isPrimary = true,
            ),
            RemoteDisplayInfo(
                id = 1,
                name = "显示屏 2",
                width = 1920,
                height = 1080,
                refreshHz = 60,
            ),
        ),
        videoWidth = 2560,
        videoHeight = 1440,
        telemetry = SessionTelemetryUi(
            path = TransportPathUi.DIRECT_LAN,
            rttMs = 4,
            fps = 60f,
            bitrateKbps = 18_500,
            frameDelayMs = 3.2f,
            packetLossPct = 0f,
            width = 2560,
            height = 1440,
        ),
        capabilities = HostCapabilityUi(supportsMobileViewportFit = true),
    ),
    private val onDisconnected: () -> Unit = {},
) : RemoteSessionController {
    private val _state = MutableStateFlow(initialState)
    override val state: StateFlow<RemoteSessionUiState> = _state.asStateFlow()

    var surfaceAttached: Boolean = false
        private set
    var modifiersReleaseCount: Int = 0
        private set
    val recordedHidEvents = mutableListOf<Triple<Int, Boolean, Int>>()
    val recordedTextEvents = mutableListOf<String>()

    override fun attachSurface(surface: Surface, width: Int, height: Int) {
        surfaceAttached = true
    }

    override fun detachSurface() {
        surfaceAttached = false
    }

    override fun sendMouseMove(displayId: Int, xNorm: Int, yNorm: Int) {
        if (_state.value.interactionMode == SessionInteractionMode.VIEW_ONLY) return
        val ux = (xNorm.coerceIn(0, 65535) / 65535f).coerceIn(0f, 1f)
        val uy = (yNorm.coerceIn(0, 65535) / 65535f).coerceIn(0f, 1f)
        _state.update { it.copy(cursor = it.cursor.copy(xUnit = ux, yUnit = uy)) }
    }

    override fun sendMouseRelative(dx: Int, dy: Int) {
        if (_state.value.interactionMode == SessionInteractionMode.VIEW_ONLY) return
        _state.update { cur ->
            val w = cur.videoWidth.coerceAtLeast(1)
            val h = cur.videoHeight.coerceAtLeast(1)
            val nx = (cur.cursor.xUnit + dx.toFloat() / w.toFloat()).coerceIn(0f, 1f)
            val ny = (cur.cursor.yUnit + dy.toFloat() / h.toFloat()).coerceIn(0f, 1f)
            cur.copy(cursor = cur.cursor.copy(xUnit = nx, yUnit = ny))
        }
    }

    override fun sendMouseButton(
        button: RemoteMouseButton,
        pressed: Boolean,
        displayId: Int,
        xNorm: Int?,
        yNorm: Int?,
    ) {
        if (_state.value.interactionMode == SessionInteractionMode.VIEW_ONLY) return
        if (xNorm != null && yNorm != null) {
            sendMouseMove(displayId, xNorm, yNorm)
        }
    }

    override fun sendMouseWheel(deltaX: Int, deltaY: Int, highRes: Boolean) = Unit

    override fun sendKeyHid(hidUsage: Int, pressed: Boolean, modifiersMask: Int) {
        if (_state.value.interactionMode == SessionInteractionMode.VIEW_ONLY) return
        recordedHidEvents += Triple(hidUsage, pressed, modifiersMask)
    }

    override fun sendKeyCombo(hidUsages: List<Int>) {
        if (_state.value.interactionMode == SessionInteractionMode.VIEW_ONLY) return
        hidUsages.forEach { sendKeyHid(it, true, 0) }
        hidUsages.asReversed().forEach { sendKeyHid(it, false, 0) }
    }

    override fun sendText(text: String) {
        if (_state.value.interactionMode == SessionInteractionMode.VIEW_ONLY || text.isEmpty()) return
        recordedTextEvents += text
    }

    override fun releaseAllModifiers() {
        modifiersReleaseCount += 1
    }

    override fun setInteractionMode(mode: SessionInteractionMode) {
        if (!_state.value.grantedFullControl && mode != SessionInteractionMode.VIEW_ONLY) {
            _state.update {
                it.copy(
                    interactionMode = SessionInteractionMode.VIEW_ONLY,
                    bannerMessage = "当前会话为只读观看授权，无法切换操控模式",
                )
            }
            return
        }
        if (mode == SessionInteractionMode.VIEW_ONLY) {
            releaseAllModifiers()
        }
        _state.update { it.copy(interactionMode = mode) }
    }

    override fun switchDisplay(displayId: Int) {
        _state.update { cur ->
            val target = cur.displays.find { it.id == displayId } ?: return@update cur
            cur.copy(
                activeDisplayId = displayId,
                videoWidth = target.width,
                videoHeight = target.height,
                telemetry = cur.telemetry.copy(width = target.width, height = target.height),
            )
        }
    }

    override fun attachVirtualDisplay(width: Int, height: Int, refreshHz: Int) {
        _state.update { cur ->
            if (cur.displays.size >= 5) {
                return@update cur.copy(bannerMessage = "显示器总数已达 5 块上限")
            }
            val nextId = (cur.displays.maxOfOrNull { it.id } ?: 0) + 1
            val vd = RemoteDisplayInfo(
                id = nextId,
                name = "虚拟屏 $nextId",
                width = width,
                height = height,
                refreshHz = refreshHz,
                isVirtual = true,
            )
            cur.copy(
                displays = cur.displays + vd,
                activeDisplayId = nextId,
                videoWidth = width,
                videoHeight = height,
            )
        }
    }

    override fun detachVirtualDisplay(displayId: Int) {
        _state.update { cur ->
            val remaining = cur.displays.filterNot { it.id == displayId && it.isVirtual }
            val fallback = remaining.firstOrNull() ?: return@update cur
            cur.copy(
                displays = remaining,
                activeDisplayId = if (cur.activeDisplayId == displayId) fallback.id else cur.activeDisplayId,
                videoWidth = fallback.width,
                videoHeight = fallback.height,
            )
        }
    }

    override fun setPhoneAspectVirtualDisplay(
        enabled: Boolean,
        widthPx: Int,
        heightPx: Int,
        refreshHz: Int,
        exclusive: Boolean,
    ) {
        _state.update {
            it.copy(
                phoneAspectVirtualDisplayEnabled = enabled,
                phoneAspectVirtualDisplayExclusive = enabled && exclusive,
                phoneAspectVirtualDisplayPending = false,
            )
        }
        if (enabled) {
            attachVirtualDisplay(widthPx.coerceAtLeast(1280), heightPx.coerceAtLeast(720), refreshHz)
        }
    }

    override fun setDisplayDpiScale(displayId: Int, scalePercent: Int) {
        _state.update { cur ->
            cur.copy(
                displays = cur.displays.map { d ->
                    if (d.id == displayId) d.copy(dpiScalePercent = scalePercent) else d
                },
            )
        }
    }

    override fun setStreamQuality(tier: StreamQualityTier, targetFps: Int) {
        _state.update { it.copy(qualityTier = tier, targetFps = targetFps) }
    }

    override fun setForceRelay(enabled: Boolean) {
        _state.update { cur ->
            cur.copy(
                forceRelay = enabled,
                telemetry = cur.telemetry.copy(
                    path = if (enabled) TransportPathUi.RELAY else TransportPathUi.DIRECT_LAN,
                ),
            )
        }
    }

    override fun setLocalAudioMuted(muted: Boolean) {
        _state.update { it.copy(localAudioMuted = muted) }
    }

    override fun setMicPassthrough(enabled: Boolean) {
        _state.update { it.copy(micPassthroughEnabled = enabled) }
    }

    override fun setHostMuted(muted: Boolean) {
        _state.update { it.copy(hostAudioMuted = muted) }
    }

    override fun setPrivacyScreen(enabled: Boolean) {
        _state.update { it.copy(privacyScreenEnabled = enabled) }
    }

    override fun setLockOnDisconnect(enabled: Boolean) {
        _state.update { it.copy(lockOnDisconnectEnabled = enabled) }
    }

    override fun setLandscapeLocked(landscape: Boolean) {
        _state.update { it.copy(landscapeLocked = landscape) }
    }

    override fun sendCtrlAltDel() {
        _state.update { it.copy(bannerMessage = "已向被控端发送 Ctrl+Alt+Del") }
    }

    override fun sendPowerCommand(command: RemotePowerCommand) {
        _state.update { it.copy(bannerMessage = "已下发电源指令：${command.name}") }
    }

    override fun syncClipboardToRemote(textOverride: String?) {
        _state.update { it.copy(bannerMessage = "已将手机剪贴板发送至远端电脑") }
    }

    override fun requestIdr() {
        _state.update { it.copy(bannerMessage = "已请求关键帧刷新画面") }
    }

    override fun dismissBanner() {
        _state.update { it.copy(bannerMessage = null, errorMessage = null) }
    }

    override fun setMobileWindowFit(
        enabled: Boolean,
        canvasWidthPt: Int,
        canvasHeightPt: Int,
        devicePixelRatioX100: Int,
        isTablet: Boolean,
    ) {
        _state.update {
            it.copy(
                mobileWindowFitEnabled = enabled,
                mobileWindowFitActive = enabled,
                mobileWindowFitUserOverridden = false,
                mobileWindowFitDetail = if (enabled) "活动窗口已贴合 ${canvasWidthPt}×${canvasHeightPt}pt" else null,
            )
        }
    }

    override fun adjustRemoteFontZoom(delta: Int) {
        _state.update {
            val next = if (delta == 0) 0 else (it.remoteFontZoomSteps + delta).coerceIn(-4, 6)
            it.copy(remoteFontZoomSteps = next)
        }
    }

    override fun restoreAllRemoteWindows() {
        _state.update {
            it.copy(
                mobileWindowFitEnabled = false,
                mobileWindowFitActive = false,
                remoteFontZoomSteps = 0,
                bannerMessage = "已还原远端全部窗口几何与字号",
            )
        }
    }

    override fun reconnect() {
        releaseAllModifiers()
        _state.update {
            it.copy(
                phase = SessionLifecyclePhase.STREAMING,
                reconnectAttempt = 0,
                errorMessage = null,
            )
        }
    }

    override fun disconnect() {
        releaseAllModifiers()
        detachSurface()
        _state.update { it.copy(phase = SessionLifecyclePhase.CLOSED) }
        onDisconnected()
    }
}
