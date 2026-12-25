// @author kongweiguang
package com.nndesk.mobile.ui.session

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.ui.Alignment
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.nndesk.mobile.bridge.RemoteSessionController
import com.nndesk.mobile.bridge.SessionInteractionMode
import com.nndesk.mobile.bridge.SessionLifecyclePhase
import com.nndesk.mobile.theme.NnDeskTheme
import com.nndesk.mobile.ui.components.StableTopBanner
import kotlinx.coroutines.launch

/**
 * 沉浸式远程桌面会话顶层视窗（`RemoteSessionScreen`）：
 * 1. **可视区严格分栏与物理防越界裁剪**：视频画布与 0ms `CursorOverlay` 严格置于底部键盘面板上方的 `clipToBounds()` 可视区内，
 *    从布局根源杜绝远端鼠标光标越界画到虚拟键盘或抽屉按键上；
 * 2. **内置紧凑 PC 虚拟全键盘 + 系统输入法双模无缝切换**：点击「虚拟键盘」默认优先呼出仅占底约 `36%` 的
 *    半透毛玻璃 PC 全键盘（`PcVirtualKeyboard`），顶栏一键切换系统中文/语音输入法与紧凑扩展栏；
 * 3. **键盘展开自动推屏跟随与 `1.0x` 垂直拖动**：当键盘面板展开缩小可视高度时，自动根据当前光标归一化 `Y` 坐标将远端画面平滑上移聚焦，
 *    收起键盘后平滑归位；
 * 4. **零背景重影与虚拟鼠标快捷胶囊**：控制中心或外部工具抽屉打开时自动隐藏悬浮球与顶部 HUD 胶囊。
 */
@Composable
fun RemoteSessionScreen(
    controller: RemoteSessionController,
    onOpenFileTransfer: () -> Unit,
    onExitSession: () -> Unit,
    modifier: Modifier = Modifier,
    externalOverlayOpen: Boolean = false,
    onMinimizeSession: (() -> Unit)? = null,
) {
    val uiState by controller.state.collectAsStateWithLifecycle()
    val density = LocalDensity.current
    val scope = rememberCoroutineScope()
    val softwareKeyboardController = LocalSoftwareKeyboardController.current

    SessionWindowImmersiveEffect(landscapeLocked = uiState.landscapeLocked)

    LaunchedEffect(uiState.phase) {
        if (uiState.phase == SessionLifecyclePhase.CLOSED) {
            onExitSession()
        }
    }

    val deviceMaxRefreshHz = rememberDeviceMaxRefreshHz()
    val canvasFocusRequester = remember { FocusRequester() }
    val imeFocusRequester = remember { FocusRequester() }

    // 本地 0ms 光标实时单位坐标
    var cursorU by remember { mutableFloatStateOf(uiState.cursor.xUnit.coerceIn(0f, 1f)) }
    var cursorV by remember { mutableFloatStateOf(uiState.cursor.yUnit.coerceIn(0f, 1f)) }

    // 画布双指捏合缩放与键盘避让平移状态；切换远端显示器时归位 1.0x
    var viewportTransform by remember(uiState.activeDisplayId) {
        mutableStateOf(ViewportTransform())
    }

    // 贴边悬浮球、虚拟鼠标胶囊、控制中心与双模键盘显隐状态
    var dockEdge by rememberSaveable { mutableStateOf(ControlBallDockEdge.RIGHT) }
    var ballVerticalFraction by rememberSaveable { mutableFloatStateOf(0.38f) }
    var controlCenterOpen by rememberSaveable { mutableStateOf(false) }
    var keyboardMode by rememberSaveable { mutableStateOf(SessionKeyboardMode.HIDDEN) }
    var wasSystemImeShown by remember { mutableStateOf(false) }
    val isImeOpen = WindowInsets.ime.getBottom(density) > 0
    var showTelemetryPill by rememberSaveable { mutableStateOf(true) }
    var showVirtualMousePad by rememberSaveable { mutableStateOf(false) }
    var longPressDragEnabled by rememberSaveable { mutableStateOf(false) }
    var externalMouseActive by remember { mutableStateOf(false) }

    val rippleAnim = remember { Animatable(1f) }
    var rippleOrigin by remember { mutableStateOf<Pair<Float, Float>?>(null) }

    val stickyMachine = remember { StickyModifierMachine() }
    var modifierStates by remember { mutableStateOf(stickyMachine.snapshot()) }

    val canSendInput = uiState.phase == SessionLifecyclePhase.STREAMING && uiState.canMutateRemote

    fun dispatchKeyboardWireCommands(commands: List<KeyboardWireCommand>) {
        if (commands.isEmpty()) return
        dispatchSessionKeyboardCommands(commands, canSendInput, controller)
        modifierStates = stickyMachine.snapshot()
    }

    fun resetAndReleaseModifiers() {
        val cmds = stickyMachine.forceReleaseAll()
        modifierStates = stickyMachine.snapshot()
        dispatchKeyboardWireCommands(cmds)
    }

    SessionModifierReleaseGuard(
        controller = controller,
        interactionMode = uiState.interactionMode,
        phase = uiState.phase,
        onResetLocalStickyState = {
            stickyMachine.forceReleaseAll()
            modifierStates = stickyMachine.snapshot()
        },
    )

    // 观看模式或只读授权自动收起虚拟键盘；切回内置 PC 键盘或隐藏键盘时确保系统 IME 隐藏并归还画布焦点
    LaunchedEffect(uiState.interactionMode, uiState.grantedFullControl) {
        if (!uiState.canMutateRemote) {
            keyboardMode = SessionKeyboardMode.HIDDEN
        } else if (uiState.interactionMode == SessionInteractionMode.POINTER) {
            cursorU = uiState.cursor.xUnit.coerceIn(0f, 1f)
            cursorV = uiState.cursor.yUnit.coerceIn(0f, 1f)
        }
    }

    LaunchedEffect(keyboardMode) {
        wasSystemImeShown = false
        if (keyboardMode != SessionKeyboardMode.SYSTEM_IME) {
            softwareKeyboardController?.hide()
            runCatching { canvasFocusRequester.requestFocus() }
        }
    }

    // 监听系统导航栏「▼」或输入法收起键：IME 由开变关时同步释放粘滞键并归位 HIDDEN，避免扩展栏僵留
    LaunchedEffect(isImeOpen, keyboardMode) {
        if (keyboardMode == SessionKeyboardMode.SYSTEM_IME) {
            if (isImeOpen) {
                wasSystemImeShown = true
            } else if (wasSystemImeShown) {
                wasSystemImeShown = false
                resetAndReleaseModifiers()
                keyboardMode = SessionKeyboardMode.HIDDEN
            }
        }
    }

    val transitionMs = NnDeskTheme.motion.transitionDurationMs
    val rippleDurationMs = transitionMs.coerceAtLeast(80)

    fun gracefulExitSession() {
        resetAndReleaseModifiers()
        controller.disconnect()
        onExitSession()
    }

    // 系统返回手势分层处理：先关抽屉 -> 再收虚拟键盘 -> 最后呼出控制中心确认退出
    BackHandler {
        when {
            controlCenterOpen -> controlCenterOpen = false
            keyboardMode != SessionKeyboardMode.HIDDEN -> {
                resetAndReleaseModifiers()
                keyboardMode = SessionKeyboardMode.HIDDEN
            }
            uiState.phase != SessionLifecyclePhase.STREAMING -> gracefulExitSession()
            else -> {
                resetAndReleaseModifiers()
                controlCenterOpen = true
            }
        }
    }

    val effectiveKeyboardMode = if (!uiState.canMutateRemote) SessionKeyboardMode.HIDDEN else keyboardMode
    val anyOverlayOpen = controlCenterOpen || externalOverlayOpen

    BoxWithConstraints(
        modifier = modifier
            .fillMaxSize()
            .background(NnDeskTheme.colors.videoCanvasBackdrop),
    ) {
        val fullWidthPx = with(density) { maxWidth.toPx() }
        val fullHeightPx = with(density) { maxHeight.toPx() }

        SessionWindowFitAutoSyncEffect(
            enabled = uiState.mobileWindowFitEnabled,
            supportsMobileViewportFit = uiState.capabilities.supportsMobileViewportFit,
            canMutate = uiState.canMutateRemote,
            userOverridden = uiState.mobileWindowFitUserOverridden,
            fullWidthPx = fullWidthPx,
            fullHeightPx = fullHeightPx,
            controller = controller,
        )

        SessionAdaptiveDisplayAutoSyncEffect(
            enabled = uiState.phoneAspectVirtualDisplayEnabled,
            exclusive = uiState.phoneAspectVirtualDisplayExclusive,
            pending = uiState.phoneAspectVirtualDisplayPending,
            supportsVirtualDisplay = uiState.capabilities.supportsVirtualDisplay,
            canMutate = uiState.canMutateRemote,
            landscapeLocked = uiState.landscapeLocked,
            fullWidthPx = fullWidthPx,
            fullHeightPx = fullHeightPx,
            deviceMaxRefreshHz = deviceMaxRefreshHz,
            controller = controller,
        )

        var measuredVisibleHeightPx by remember(fullHeightPx) { mutableFloatStateOf(fullHeightPx) }
        val rawBottomOccludedPx = (fullHeightPx - measuredVisibleHeightPx).coerceAtLeast(0f)

        SessionKeyboardOcclusionSyncEffect(
            fullWidthPx = fullWidthPx,
            fullHeightPx = fullHeightPx,
            rawBottomOccludedPx = rawBottomOccludedPx,
            videoWidth = uiState.videoWidth,
            videoHeight = uiState.videoHeight,
            cursorU = cursorU,
            cursorV = cursorV,
            viewportTransform = viewportTransform,
            onTransformChanged = { viewportTransform = it },
        )

        // 平滑过渡键盘开合带来的垂直避让偏移，手势拖拽中保持即时响应
        val animatedPanY by animateFloatAsState(
            targetValue = viewportTransform.panY,
            animationSpec = tween(durationMillis = transitionMs, easing = FastOutSlowInEasing),
            label = "sessionViewportPanY",
        )
        val renderedTransform = ViewportTransform(
            zoom = viewportTransform.zoom,
            panX = viewportTransform.panX,
            panY = animatedPanY,
        )

        val geometry = remember(
            fullWidthPx,
            fullHeightPx,
            measuredVisibleHeightPx,
            uiState.videoWidth,
            uiState.videoHeight,
            renderedTransform,
        ) {
            SessionViewportGeometry(
                containerWidthPx = fullWidthPx,
                containerHeightPx = fullHeightPx,
                rawRemoteWidth = uiState.videoWidth,
                rawRemoteHeight = uiState.videoHeight,
                rawTransform = renderedTransform,
                rawBottomOccludedPx = rawBottomOccludedPx,
            )
        }

        // 上下分栏结构：上方 weight(1f) 为严格 clipToBounds 的纯净画面与光标区，下方为紧凑键盘面板
        Column(
            modifier = Modifier
                .fillMaxSize()
                .imePadding(),
        ) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f)
                    .clipToBounds()
                    .onSizeChanged { sz ->
                        if (sz.height > 0) {
                            measuredVisibleHeightPx = sz.height.toFloat()
                        }
                    },
            ) {
                // 第 1 & 2 层：三态手势与外设捕获 + 硬件裁剪 SurfaceView + 0ms 防越界光标层
                TouchGestureEngine(
                    controller = controller,
                    interactionMode = uiState.interactionMode,
                    canSendRemoteInput = canSendInput,
                    activeDisplayId = uiState.activeDisplayId,
                    geometry = geometry,
                    cursorU = cursorU,
                    cursorV = cursorV,
                    activeModifiersMask = stickyMachine.activeModifierMask(),
                    canvasFocusRequester = canvasFocusRequester,
                    onCursorMoved = { nextU, nextV ->
                        cursorU = nextU
                        cursorV = nextV
                    },
                    onTransformChanged = { nextTf ->
                        viewportTransform = nextTf
                    },
                    onRemoteClickCompleted = {
                        dispatchKeyboardWireCommands(stickyMachine.onPointerClickCompleted())
                    },
                    onDirectTouchTapRipple = { rx, ry ->
                        rippleOrigin = rx to ry
                        scope.launch {
                            rippleAnim.snapTo(0f)
                            rippleAnim.animateTo(
                                targetValue = 1f,
                                animationSpec = tween(rippleDurationMs),
                            )
                            rippleOrigin = null
                        }
                    },
                    onExternalMouseDetected = {
                        externalMouseActive = true
                    },
                    onExternalKeyboardDetected = {
                        if (keyboardMode == SessionKeyboardMode.BUILTIN_PC) {
                            keyboardMode = SessionKeyboardMode.HIDDEN
                        }
                    },
                    longPressDragEnabled = longPressDragEnabled,
                    suspendTouchInput = anyOverlayOpen || effectiveKeyboardMode != SessionKeyboardMode.HIDDEN,
                ) {
                    VideoSurfaceCanvas(
                        controller = controller,
                        geometry = geometry,
                    )

                    val activeRipple = rippleOrigin?.let { (rx, ry) ->
                        DirectTouchRippleState(
                            containerX = rx,
                            containerY = ry,
                            progress = rippleAnim.value,
                        )
                    }
                    CursorOverlay(
                        interactionMode = uiState.interactionMode,
                        externalMouseActive = externalMouseActive,
                        cursorU = cursorU,
                        cursorV = cursorV,
                        remoteCursor = uiState.cursor,
                        geometry = geometry,
                        touchRipple = activeRipple,
                    )
                }

                // 第 3 层：顶缘状态胶囊（抽屉打开时自动隐藏，彻底消除背景重影）
                SessionTopStatusOverlay(
                    showTelemetryPill = showTelemetryPill,
                    grantedFullControl = uiState.grantedFullControl,
                    interactionMode = uiState.interactionMode,
                    phase = uiState.phase,
                    reconnectAttempt = uiState.reconnectAttempt,
                    telemetry = uiState.telemetry,
                    bannerMessage = uiState.bannerMessage,
                    overlayOpen = anyOverlayOpen,
                    onUnlockViewOnly = {
                        controller.setInteractionMode(SessionInteractionMode.POINTER)
                    },
                    onRetryReconnect = { controller.reconnect() },
                    onExitSession = ::gracefulExitSession,
                    onDismissBanner = { controller.dismissBanner() },
                    inputElevationRequired = uiState.inputElevationRequired,
                    inputElevationPending = uiState.inputElevationPending,
                    onRequestInputElevation = { controller.requestInputElevation() },
                    onDismissInputElevation = { controller.dismissInputElevationBanner() },
                )

                // 第 4 层：可选虚拟鼠标左右键 / 拖拽锁 / 滚轮悬浮小胶囊
                VirtualMouseFloatingPad(
                    visible = showVirtualMousePad && !anyOverlayOpen,
                    canSendRemoteInput = canSendInput,
                    containerWidthPx = fullWidthPx,
                    containerHeightPx = geometry.visibleHeightPx,
                    activeDisplayId = uiState.activeDisplayId,
                    cursorU = cursorU,
                    cursorV = cursorV,
                    controller = controller,
                    onRemoteClickCompleted = {
                        dispatchKeyboardWireCommands(stickyMachine.onPointerClickCompleted())
                    },
                    onRequestHide = { showVirtualMousePad = false },
                )

                // 第 5 层：NN 品牌徽标 + 延迟微胶囊悬浮球（抽屉打开时自动隐藏）
                FloatingControlBall(
                    containerWidthPx = fullWidthPx,
                    containerHeightPx = geometry.visibleHeightPx,
                    dockEdge = dockEdge,
                    verticalFraction = ballVerticalFraction,
                    interactionMode = uiState.interactionMode,
                    phase = uiState.phase,
                    telemetry = uiState.telemetry,
                    controlCenterOpen = controlCenterOpen,
                    hiddenByOverlay = externalOverlayOpen,
                    onDockChanged = { nextEdge, nextFrac ->
                        dockEdge = nextEdge
                        ballVerticalFraction = nextFrac
                    },
                    onClick = {
                        resetAndReleaseModifiers()
                        controlCenterOpen = true
                    },
                )
            }

            // 第 6 层：底部双模虚拟键盘坞（默认内置 36% 紧凑 PC 全键盘，支持一键切换系统中文/语音输入法）
            SessionBottomKeyboardDock(
                effectiveKeyboardMode = effectiveKeyboardMode,
                peerOs = uiState.peerOs,
                fullWidthPx = fullWidthPx,
                fullHeightPx = fullHeightPx,
                canSendInput = canSendInput,
                stickyMachine = stickyMachine,
                modifierStates = modifierStates,
                imeFocusRequester = imeFocusRequester,
                controller = controller,
                onDispatchCommands = ::dispatchKeyboardWireCommands,
                onResetAndRelease = ::resetAndReleaseModifiers,
                onChangeMode = { keyboardMode = it },
            )
        }

        // 第 7 层：多阶段建连握手轻卡片 / 连接失败恢复卡
        SessionLifecycleStateCardOverlay(
            phase = uiState.phase,
            peerName = uiState.peerName,
            errorMessage = uiState.errorMessage,
            onRetry = { controller.reconnect() },
            onCancelOrExit = ::gracefulExitSession,
        )

        // 第 8 层：毛玻璃控制中心抽屉
        ControlCenterSheet(
            visible = controlCenterOpen,
            dockEdge = dockEdge,
            containerWidthPx = fullWidthPx,
            containerHeightPx = fullHeightPx,
            deviceMaxRefreshHz = deviceMaxRefreshHz,
            isCanvasZoomed = geometry.transform.isZoomed || geometry.transform.panY != 0f,
            showTelemetryPill = showTelemetryPill,
            showVirtualMousePad = showVirtualMousePad,
            uiState = uiState,
            controller = controller,
            onDismiss = { controlCenterOpen = false },
            onOpenVirtualKeyboard = {
                if (!uiState.grantedFullControl) return@ControlCenterSheet
                if (uiState.interactionMode == SessionInteractionMode.VIEW_ONLY) {
                    controller.setInteractionMode(SessionInteractionMode.POINTER)
                }
                externalMouseActive = false
                keyboardMode = SessionKeyboardMode.BUILTIN_PC
            },
            onResetCanvasZoom = {
                viewportTransform = ViewportTransform()
            },
            onToggleTelemetryPill = { showTelemetryPill = it },
            onToggleVirtualMousePad = { showVirtualMousePad = it },
            longPressDragEnabled = longPressDragEnabled,
            onToggleLongPressDrag = { longPressDragEnabled = it },
            onOpenFileTransfer = {
                resetAndReleaseModifiers()
                keyboardMode = SessionKeyboardMode.HIDDEN
                onOpenFileTransfer()
            },
            onExitSession = ::gracefulExitSession,
            // 最小化：先释放粘滞键并收起键盘/抽屉，再交由导航回主控台；绝不调用 disconnect，会话保持在线。
            onMinimize = onMinimizeSession?.let { minimize ->
                {
                    resetAndReleaseModifiers()
                    keyboardMode = SessionKeyboardMode.HIDDEN
                    controlCenterOpen = false
                    minimize()
                }
            },
        )

        // 第 9 层：顶层自动消隐提示条（位于控制中心抽屉之上，确保抽屉内复制/报错实时可见且 48dp 可关）
        val cutout = WindowInsets.displayCutout.asPaddingValues()
        StableTopBanner(
            message = uiState.bannerMessage,
            onDismiss = { controller.dismissBanner() },
            modifier = Modifier
                .align(Alignment.TopCenter)
                .padding(cutout),
        )
    }
}
