// @author kongweiguang
package com.nndesk.mobile.bridge

import android.view.Surface
import com.nndesk.mobile.bridge.RustCoreMappers.mergeIntoCursor
import com.nndesk.mobile.bridge.RustCoreMappers.mergeIntoUiState
import com.nndesk.mobile.bridge.RustCoreMappers.readableError
import com.nndesk.mobile.bridge.RustCoreMappers.toCoreApp
import com.nndesk.mobile.bridge.RustCoreMappers.toCoreButton
import com.nndesk.mobile.bridge.RustCoreMappers.toCoreMode
import com.nndesk.mobile.bridge.RustCoreMappers.toCorePower
import com.nndesk.mobile.bridge.RustCoreMappers.toCorePreset
import com.nndesk.mobile.core.MobileConnectRequest
import com.nndesk.mobile.core.MobileCoreRuntime
import com.nndesk.mobile.core.MobileCursorSnapshot
import com.nndesk.mobile.core.MobileRemoteSessionInterface
import com.nndesk.mobile.core.MobileSessionListener
import com.nndesk.mobile.core.MobileSessionSnapshot
import com.nndesk.mobile.core.NnDeskNativeBridge
import com.nndesk.mobile.service.ClipboardBridge
import com.nndesk.mobile.service.SessionAudioPump
import com.nndesk.mobile.service.SessionCloseFlush
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/**
 * 直连 Rust `MobileRemoteSession` + JNI `NnDeskNativeBridge` 的生产级远程桌面会话控制器。
 *
 * 关键保证：
 * 1. 支持 `SurfaceView` 先于 QUIC 握手就绪时缓存 `Surface`，握手完成后 0ms 自动挂载硬解；
 * 2. `detachSurface()` 在调用线程同步立即调用 `nativeDetachVideoSurface` 释放 `AMediaCodec` 与 `ANativeWindow`；
 * 3. 连接建立后自动联动低延迟双声道 `AudioTrack` 与麦克风 `AudioRecord` PCM16 零分配泵；
 * 4. 退出或取消连接时幂等释放远端修饰键、拔除自适应虚拟屏并通知前台服务下线；
 * 5. **`connectGeneration` 代次守卫**（对齐 iOS `RemoteSessionStore`）：每次全新建连换代，旧句柄迟到的回调一律丢弃；
 *    会话进入 `FAILED` 终态立即回收已关闭的死句柄，「重新连接」用上次参数全新建连，绝不对死句柄空调 `reconnect()`。
 */
internal class RustSessionControllerAdapter(
    private val runtime: MobileCoreRuntime?,
    connectRequest: MobileConnectRequest,
    initialDisplayName: String,
    initialDeviceId: String?,
    defaultLandscape: Boolean,
    initialLaunchApp: RemoteAppItemUi? = null,
    private val clipboardBridge: ClipboardBridge?,
    private val onForegroundStateChanged: (active: Boolean, peerName: String?, micActive: Boolean) -> Unit,
    private val onConnectionFailure: (Throwable) -> Unit = {},
    private val onSessionClosed: (RustSessionControllerAdapter) -> Unit,
    private val connectSessionFn: suspend (MobileConnectRequest, MobileSessionListener) -> MobileRemoteSessionInterface =
        { req, listener -> requireNotNull(runtime).connectSession(req, listener) },
    private val attachVideoSurfaceFn: (Long, Surface, Int, Int) -> Long = NnDeskNativeBridge::nativeAttachVideoSurface,
    private val detachVideoSurfaceFn: (Long) -> Unit = NnDeskNativeBridge::nativeDetachVideoSurface,
    private val captureSurfaceReleaseWatermarkFn: (Long, Long) -> Long =
        NnDeskNativeBridge::nativeCaptureSurfaceReleaseWatermark,
    private val commitSurfacePresentationFn: (Long, Long, Long) -> Boolean =
        NnDeskNativeBridge::nativeCommitSurfacePresentation,
    private val audioPump: SessionAudioPump = SessionAudioPump(
        pullPlaybackPcm16 = NnDeskNativeBridge::nativePullPlaybackPcm16,
        pushMicPcm16 = NnDeskNativeBridge::nativePushMicPcm16,
    ),
) : RemoteSessionController {

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    // 独立单通道 FIFO 队列：严格按用户操作顺序串行送达控制指令，避免并发乱序且不阻塞建连与诊断
    private val controlQueue = Channel<Pair<Long, suspend (MobileRemoteSessionInterface) -> Unit>>(Channel.UNLIMITED)
    private val surfaceSlot = SessionSurfaceSlot(
        attachVideoSurfaceFn,
        detachVideoSurfaceFn,
        captureSurfaceReleaseWatermarkFn,
        commitSurfacePresentationFn,
    )
    private val closed = AtomicBoolean(false)
    private val pendingInitialLaunchApp = AtomicReference(initialLaunchApp)
    private val connectGeneration = AtomicLong(0L)

    @Volatile
    private var lastConnectRequest: MobileConnectRequest = connectRequest

    private val rustSession: MobileRemoteSessionInterface? get() = surfaceSlot.session

    private var connectJob: Job? = null
    private var timerJob: Job? = null

    private val _state = MutableStateFlow(
        RemoteSessionUiState(
            deviceId = initialDeviceId,
            endpointId = connectRequest.ticketOrEndpoint,
            peerName = initialDisplayName,
            phase = SessionLifecyclePhase.RESOLVING_PEER,
            interactionMode = with(RustCoreMappers) { connectRequest.initialInteractionMode.toUiMode() },
            qualityTier = with(RustCoreMappers) { connectRequest.qualityPreset.toUiTier() },
            targetFps = connectRequest.targetFps,
            localAudioMuted = !connectRequest.audioEnabled,
            landscapeLocked = defaultLandscape,
        ),
    )
    override val state: StateFlow<RemoteSessionUiState> = _state.asStateFlow()

    private val elevation = SessionElevationCoordinator(scope, _state, connectGeneration::get)

    init {
        scope.launch(Dispatchers.IO.limitedParallelism(1)) {
            for ((gen, block) in controlQueue) {
                if (closed.get() || gen != connectGeneration.get()) continue
                val session = rustSession ?: continue
                runCatching { block(session) }.onFailure { err ->
                    if (closed.get() || gen != connectGeneration.get()) return@onFailure
                    val fresh = runCatching { session.snapshot() }.getOrNull()
                    val msg = readableError(err)
                    _state.update { cur -> (fresh?.mergeIntoUiState(cur) ?: cur).copy(bannerMessage = msg) }
                    val handle = runCatching { session.nativeHandle() }.getOrDefault(0L)
                    if (handle != 0L) syncAudioAndForegroundService(handle)
                }
            }
        }
        startConnection(connectRequest)
    }

    /** 返回当前活跃 Rust 会话底层整数句柄（供会话内打开文件传输直接零握手复用连接）。 */
    fun activeNativeHandleOrNull(): Long? = rustSession?.nativeHandle()

    /** 在当前已连接远控会话内直接拉起指定远端桌面应用。 */
    fun launchRemoteApp(app: RemoteAppItemUi) {
        val current = rustSession
        if (current != null) {
            scope.launch { launchAppOn(current, app, "正在远端启动「${app.name}」") }
        } else {
            pendingInitialLaunchApp.set(app)
        }
    }

    /**
     * 换代并以给定参数全新建连。
     *
     * 设计原因：旧句柄（含已 `cancelled` 的 FAILED 句柄）先经 [retireSession] 回收，新代次的监听器只认自己的
     * generation，彻底杜绝旧会话迟到的快照把新会话状态打回 FAILED 或重复挂载 Surface。
     */
    private fun startConnection(request: MobileConnectRequest) {
        if (closed.get()) return
        connectJob?.cancel()
        val gen = connectGeneration.incrementAndGet()
        lastConnectRequest = request
        elevation.reset()
        resetCursorForNewGeneration()
        detachCurrentSession()?.let { retireSession(it, "superseded_by_new_connect") }
        _state.update {
            it.copy(phase = SessionLifecyclePhase.CONNECTING_TRANSPORT, errorMessage = null, reconnectAttempt = 0)
        }
        connectJob = scope.launch {
            runCatching {
                connectSessionFn(request, GenerationListener(gen))
            }.onSuccess { session ->
                if (closed.get() || gen != connectGeneration.get()) {
                    retireSession(session, "cancelled_during_handshake")
                    return@onSuccess
                }
                surfaceSlot.setSession(session)
                val snap = session.snapshot()
                _state.update { snap.mergeIntoUiState(it) }
                if (_state.value.phase == SessionLifecyclePhase.FAILED) {
                    onFatalSessionFailure(gen)
                    return@onSuccess
                }
                if (surfaceSlot.bindPendingIfPresent(session.nativeHandle())) requestIdr()
                syncAudioAndForegroundService(session.nativeHandle())
                pendingInitialLaunchApp.getAndSet(null)?.let { launchAppOn(session, it, "已为您拉起「${it.name}」") }
                startElapsedTimer()
            }.onFailure { err ->
                if (!closed.get() && gen == connectGeneration.get()) {
                    onConnectionFailure(err)
                    _state.update {
                        it.copy(phase = SessionLifecyclePhase.FAILED, errorMessage = readableError(err))
                    }
                    onForegroundStateChanged(false, null, false)
                }
            }
        }
    }

    private suspend fun launchAppOn(session: MobileRemoteSessionInterface, app: RemoteAppItemUi, okBanner: String) {
        runCatching { session.launchRemoteApp(app.toCoreApp()) }
            .onSuccess { _state.update { it.copy(bannerMessage = okBanner) } }
            .onFailure { err -> _state.update { it.copy(bannerMessage = "启动应用失败：${readableError(err)}") } }
    }

    private fun detachCurrentSession(): MobileRemoteSessionInterface? = surfaceSlot.takeSession()

    /**
     * 回收一个不再使用的会话句柄：先同步停音频泵（等待线程退出，避免 JNI 拉流命中已释放句柄），
     * 再同步解绑硬解 Surface，最后在独立 IO 协程里断开并 `close()` 释放 Rust 侧资源。
     */
    private fun retireSession(session: MobileRemoteSessionInterface, reason: String) {
        audioPump.shutdown()
        val handle = runCatching { session.nativeHandle() }.getOrDefault(0L)
        if (handle != 0L) runCatching { detachVideoSurfaceFn(handle) }
        CoroutineScope(Dispatchers.IO).launch {
            runCatching { session.releaseAllModifiers() }
            runCatching { session.disconnect(reason) }
            runCatching { (session as? AutoCloseable)?.close() }
        }
    }

    /**
     * 会话进入 `FAILED` 终态：立即销毁已关闭的死句柄并下线前台服务，保留缓存 Surface 供「重新连接」全新建连复用。
     */
    private fun onFatalSessionFailure(gen: Long) {
        if (gen != connectGeneration.get()) return
        _state.value.errorMessage?.let { onConnectionFailure(IllegalStateException(it)) }
        timerJob?.cancel()
        elevation.reset()
        detachCurrentSession()?.let { retireSession(it, "terminal_failed") }
        onForegroundStateChanged(false, null, false)
    }
    override fun attachSurface(surface: Surface, width: Int, height: Int) {
        if (!closed.get() && surfaceSlot.attach(surface, width, height)) requestIdr()
    }
    override fun detachSurface() = surfaceSlot.detach()

    /** doFrame 同步采样水位；release 输出缓冲不会调用这里。 */
    override fun captureSurfacePresentationCutoff(): SurfacePresentationCutoff? =
        surfaceSlot.capturePresentationCutoff()

    /** 只允许 UI 携带 doFrame 凭据进入；release 输出缓冲不会调用这里。 */
    override fun commitSurfacePresentation(cutoff: SurfacePresentationCutoff): Boolean =
        surfaceSlot.commitPresentation(cutoff)

    override fun sendMouseMove(displayId: Int, xNorm: Int, yNorm: Int) {
        val ux = (xNorm.coerceIn(0, 65535) / 65535f).coerceIn(0f, 1f)
        val uy = (yNorm.coerceIn(0, 65535) / 65535f).coerceIn(0f, 1f)
        _state.update { it.copy(cursor = it.cursor.copy(xUnit = ux, yUnit = uy)) }
        rustSession?.sendMouseMoveNorm(displayId, xNorm, yNorm)
    }

    override fun sendMouseMoveUnit(displayId: Int, xUnit: Float, yUnit: Float) {
        val ux = xUnit.coerceIn(0f, 1f); val uy = yUnit.coerceIn(0f, 1f)
        _state.update { it.copy(cursor = it.cursor.copy(xUnit = ux, yUnit = uy)) }
        rustSession?.sendMouseMoveUnit(displayId, ux, uy)
    }

    override fun sendMouseRelative(dx: Int, dy: Int) {
        _state.update { cur ->
            val nx = (cur.cursor.xUnit + dx.toFloat() / cur.videoWidth.coerceAtLeast(1)).coerceIn(0f, 1f)
            val ny = (cur.cursor.yUnit + dy.toFloat() / cur.videoHeight.coerceAtLeast(1)).coerceIn(0f, 1f)
            cur.copy(cursor = cur.cursor.copy(xUnit = nx, yUnit = ny))
        }
        rustSession?.sendMouseRelative(dx, dy)
    }

    override fun sendMouseButton(button: RemoteMouseButton, pressed: Boolean, displayId: Int, xNorm: Int?, yNorm: Int?) =
        sendMouseButtonUnit(
            button, pressed, displayId,
            xNorm?.let { (it.coerceIn(0, 65535) / 65535f).coerceIn(0f, 1f) },
            yNorm?.let { (it.coerceIn(0, 65535) / 65535f).coerceIn(0f, 1f) },
        )

    override fun sendMouseButtonUnit(button: RemoteMouseButton, pressed: Boolean, displayId: Int, xUnit: Float?, yUnit: Float?) {
        if (xUnit != null && yUnit != null) {
            _state.update { it.copy(cursor = it.cursor.copy(xUnit = xUnit.coerceIn(0f, 1f), yUnit = yUnit.coerceIn(0f, 1f))) }
        }
        rustSession?.sendMouseButton(button.toCoreButton(), pressed, displayId, xUnit, yUnit)
    }

    override fun sendMouseWheel(deltaX: Int, deltaY: Int, highRes: Boolean) { rustSession?.sendMouseWheel(deltaX, deltaY, highRes) }
    override fun sendKeyHid(hidUsage: Int, pressed: Boolean, modifiersMask: Int) { rustSession?.sendHidKey(hidUsage, pressed, modifiersMask) }
    override fun sendKeyCombo(hidUsages: List<Int>) { rustSession?.sendKeyCombo(hidUsages) }
    override fun sendText(text: String) { rustSession?.sendText(text) }
    override fun releaseAllModifiers() { rustSession?.releaseAllModifiers() }

    /**
     * 切换本地操控模式：只读授权会话强制锁定为 `VIEW_ONLY` 并给出明确提示，杜绝假解锁画假光标空转。
     */
    override fun setInteractionMode(mode: SessionInteractionMode) {
        if (!_state.value.grantedFullControl && mode != SessionInteractionMode.VIEW_ONLY) {
            _state.update {
                it.copy(interactionMode = SessionInteractionMode.VIEW_ONLY, bannerMessage = "当前会话为只读观看授权，无法切换操控模式")
            }
            return
        }
        _state.update { it.copy(interactionMode = mode) }
        rustSession?.setControlInteractionMode(mode.toCoreMode())
    }

    override fun switchDisplay(displayId: Int) = launchControl { it.switchDisplay(displayId) }
    override fun attachVirtualDisplay(width: Int, height: Int, refreshHz: Int) = launchMutation { it.createVirtualDisplay(width, height, refreshHz) }
    override fun detachVirtualDisplay(displayId: Int) = launchMutation { it.removeVirtualDisplay(displayId) }
    override fun setPhoneAspectVirtualDisplay(enabled: Boolean, widthPx: Int, heightPx: Int, refreshHz: Int) =
        launchMutation { it.setAdaptiveMobileDisplay(enabled, widthPx, heightPx, refreshHz) }
    override fun setDisplayDpiScale(displayId: Int, scalePercent: Int) = launchMutation { it.setDisplayDpiScale(displayId, scalePercent) }
    override fun setStreamQuality(tier: StreamQualityTier, targetFps: Int) = launchControl { it.setStreamQuality(tier.toCorePreset(), targetFps) }
    override fun setForceRelay(enabled: Boolean) = launchControl { it.setForceRelay(enabled) }

    override fun setLocalAudioMuted(muted: Boolean) {
        _state.update { it.copy(localAudioMuted = muted) }
        launchControl { session ->
            session.setLocalAudioMuted(muted)
            syncAudioAndForegroundService(session.nativeHandle())
        }
    }

    override fun setMicPassthrough(enabled: Boolean) {
        _state.update { it.copy(micPassthroughEnabled = enabled) }
        launchControl { session ->
            session.setMicPassthrough(enabled)
            syncAudioAndForegroundService(session.nativeHandle())
        }
    }

    override fun setHostMuted(muted: Boolean) = launchMutation { it.setHostAudioMuted(muted) }
    override fun setPrivacyScreen(enabled: Boolean) = launchMutation { it.setPrivacyCurtain(enabled) }
    override fun setLockOnDisconnect(enabled: Boolean) = launchMutation { it.setAutoLockOnDisconnect(enabled) }
    override fun setLandscapeLocked(landscape: Boolean) { _state.update { it.copy(landscapeLocked = landscape) } }
    override fun sendCtrlAltDel() = sendPowerCommand(RemotePowerCommand.SEND_CTRL_ALT_DEL)
    override fun sendPowerCommand(command: RemotePowerCommand) = launchMutation { it.sendPowerAction(command.toCorePower()) }

    override fun syncClipboardToRemote(textOverride: String?) {
        if (!_state.value.canMutateRemote) return
        val text = textOverride ?: clipboardBridge?.readPrimaryText()
        if (text.isNullOrEmpty()) {
            _state.update { it.copy(bannerMessage = "手机剪贴板当前没有可发送的文本") }
            return
        }
        launchControl { session ->
            session.sendClipboardText(text)
            _state.update { it.copy(bannerMessage = "已同步剪贴板至远端电脑") }
        }
    }

    override fun requestIdr() = launchControl { it.requestIdr() }

    override fun requestInputElevation() {
        val session = rustSession ?: return
        elevation.request { session.requestInputElevation() }
    }

    override fun dismissInputElevationBanner() {
        _state.update { it.copy(inputElevationRequired = false) }
    }

    override fun setMobileWindowFit(enabled: Boolean, canvasWidthPt: Int, canvasHeightPt: Int, devicePixelRatioX100: Int, isTablet: Boolean) {
        if (!_state.value.canMutateRemote) return
        if (!_state.value.capabilities.supportsMobileViewportFit) {
            _state.update { it.copy(bannerMessage = "远端电脑版本暂不支持单窗就地自适应，请升级至新版") }
            return
        }
        _state.update { it.copy(mobileWindowFitEnabled = enabled) }
        launchControl { it.setMobileWindowFit(enabled, canvasWidthPt, canvasHeightPt, devicePixelRatioX100, isTablet) }
    }

    override fun adjustRemoteFontZoom(delta: Int) {
        if (_state.value.canMutateRemote && _state.value.capabilities.supportsMobileViewportFit) {
            launchControl { it.adjustRemoteFontZoom(delta) }
        }
    }

    override fun restoreAllRemoteWindows() {
        if (!_state.value.canMutateRemote || !_state.value.capabilities.supportsMobileViewportFit) return
        launchControl {
            it.restoreAllRemoteWindows()
            _state.update { cur -> cur.copy(bannerMessage = "已请求还原被控端全部窗口几何与字号") }
        }
    }

    override fun runLinkDiagnosis() {
        val session = rustSession ?: return
        if (_state.value.linkDiagnosing) return
        val gen = connectGeneration.get()
        _state.update { it.copy(linkDiagnosing = true) }
        scope.launch {
            runCatching { session.diagnoseSessionLink().toUiDiagnosis() }
                .onSuccess { d -> if (gen == connectGeneration.get()) _state.update { it.copy(linkDiagnosis = d, linkDiagnosing = false) } }
                .onFailure { e -> if (gen == connectGeneration.get()) _state.update { it.copy(linkDiagnosing = false, bannerMessage = "链路诊断失败：${readableError(e)}") } }
        }
    }

    override fun copyTextToClipboard(label: String, text: String) {
        if (text.isBlank()) return
        clipboardBridge?.writeLocalText(label, text)
        _state.update { it.copy(bannerMessage = "已复制$label") }
    }

    override fun dismissBanner() {
        _state.update { it.copy(bannerMessage = null, errorMessage = null) }
    }

    /**
     * 手动重连：FAILED 终态或句柄已回收时用上次参数全新建连；活跃句柄则走内核快速重连，
     * 快速重连失败（句柄已 `cancelled`）同样降级为全新建连，避免对死句柄空转。
     */
    override fun reconnect() {
        if (closed.get()) return
        resetCursorForNewGeneration()
        releaseAllModifiers()
        val existing = rustSession
        if (existing == null || _state.value.phase == SessionLifecyclePhase.FAILED) {
            startConnection(lastConnectRequest)
            return
        }
        val gen = connectGeneration.get()
        scope.launch {
            runCatching { existing.reconnect() }
                .onSuccess { snap ->
                    if (gen != connectGeneration.get()) return@onSuccess
                    _state.update { snap.mergeIntoUiState(it) }
                    if (_state.value.phase == SessionLifecyclePhase.FAILED) startConnection(lastConnectRequest)
                }
                .onFailure {
                    if (gen == connectGeneration.get() && !closed.get()) startConnection(lastConnectRequest)
                }
        }
    }

    /** 清除上一代形状与可见性，保留本地归一化坐标；触点涟漪由 View 独立持有，不受影响。 */
    private fun resetCursorForNewGeneration() {
        _state.update { current ->
            current.copy(
                cursor = current.cursor.copy(
                    shapeId = 0L,
                    visible = false,
                    width = 0,
                    height = 0,
                    hotspotX = 0,
                    hotspotY = 0,
                    rgbaBytes = ByteArray(0),
                ),
            )
        }
    }

    override fun disconnect() {
        if (!closed.compareAndSet(false, true)) return
        connectGeneration.incrementAndGet()
        connectJob?.cancel()
        timerJob?.cancel()
        controlQueue.close()
        audioPump.shutdown()
        detachSurface()
        val session = detachCurrentSession()
        _state.update { it.copy(phase = SessionLifecyclePhase.CLOSED) }
        onForegroundStateChanged(false, null, false)
        onSessionClosed(this)

        CoroutineScope(Dispatchers.IO).launch {
            runCatching { session?.releaseAllModifiers() }
            runCatching { session?.disconnect("user_exit") }
            runCatching { (session as? AutoCloseable)?.close() }
            scope.cancel()
        }.also(SessionCloseFlush::track)
    }

    /**
     * 绑定单一代次的内核回调监听器：仅当 generation 仍为当前代次且会话未关闭时才转发，
     * 旧句柄迟到的快照/光标/错误回调全部静默丢弃。
     */
    private inner class GenerationListener(private val gen: Long) : MobileSessionListener {
        private fun live(): Boolean = !closed.get() && gen == connectGeneration.get()

        override fun onSessionSnapshotChanged(snapshot: MobileSessionSnapshot) {
            if (!live()) return
            _state.update { snapshot.mergeIntoUiState(it) }
            if (_state.value.phase == SessionLifecyclePhase.FAILED) {
                onFatalSessionFailure(gen)
                return
            }
            val handle = rustSession?.let { runCatching { it.nativeHandle() }.getOrDefault(0L) } ?: 0L
            syncAudioAndForegroundService(handle)
        }

        override fun onVideoSizeChanged(displayId: Int, width: Int, height: Int) {
            if (!live() || width <= 0 || height <= 0) return
            _state.update {
                it.copy(
                    activeDisplayId = displayId, videoWidth = width, videoHeight = height,
                    telemetry = it.telemetry.copy(width = width, height = height),
                )
            }
        }

        override fun onCursorUpdated(cursor: MobileCursorSnapshot) { if (live()) _state.update { it.copy(cursor = cursor.mergeIntoCursor(it.cursor)) } }
        override fun onRemoteClipboardText(text: String) { if (live() && text.isNotEmpty()) clipboardBridge?.applyRemoteClipboardText(text) }

        override fun onSystemControlAck(action: String, accepted: Boolean, detail: String?) {
            if (!live() || elevation.onAck(action, accepted, detail)) return
            if (!accepted && !detail.isNullOrBlank()) _state.update { it.copy(bannerMessage = detail) }
        }

        override fun onSessionError(message: String) {
            if (!live() || message.isBlank()) return
            onConnectionFailure(IllegalStateException(message))
            val uipi = SessionElevationPolicy.looksLikeUipiBlock(message)
            _state.update { it.copy(bannerMessage = message, inputElevationRequired = it.inputElevationRequired || uipi) }
        }
    }

    private fun syncAudioAndForegroundService(handle: Long) {
        val cur = _state.value
        val isStreaming = cur.phase == SessionLifecyclePhase.STREAMING || cur.phase == SessionLifecyclePhase.RECONNECTING
        audioPump.setPlaybackActive(handle, isStreaming && !cur.localAudioMuted)
        audioPump.setMicCaptureActive(handle, isStreaming && cur.micPassthroughEnabled)
        if (!closed.get()) onForegroundStateChanged(isStreaming, cur.peerName, cur.micPassthroughEnabled)
    }

    private fun startElapsedTimer() {
        timerJob?.cancel()
        timerJob = scope.launch {
            while (isActive && !closed.get()) {
                delay(1_000L)
                if (_state.value.phase == SessionLifecyclePhase.STREAMING) {
                    _state.update { it.copy(connectedElapsedSecs = it.connectedElapsedSecs + 1L) }
                }
            }
        }
    }

    private fun launchMutation(block: suspend (MobileRemoteSessionInterface) -> Unit) {
        if (_state.value.canMutateRemote) launchControl(block)
    }

    private fun launchControl(block: suspend (MobileRemoteSessionInterface) -> Unit) {
        if (rustSession == null || closed.get()) return
        controlQueue.trySend(connectGeneration.get() to block)
    }
}
