// @author kongweiguang
package com.nndesk.mobile.ui.session

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.nndesk.mobile.bridge.RemoteSessionController
import com.nndesk.mobile.bridge.RemoteSessionUiState
import com.nndesk.mobile.bridge.SessionInteractionMode
import com.nndesk.mobile.theme.NnDeskTheme
import com.nndesk.mobile.ui.components.LinkDiagnosisCard
import kotlin.math.roundToInt

/**
 * 毛玻璃控制中心抽屉容器与高频工具头栏（`ControlCenterSheet`）：
 * - 头部主机名、链路指标与「最小化 / 退出远控」置顶固定，最小化收起抽屉返回主控台但不断开会话；
 * - 操控模式分段条支持 4 档（鼠标指针 | 触屏直点 | 单指滚屏 | 观看模式）；
 * - 全部交互项严格满足 `>= 48.dp × 48.dp` 最小触控热区，零硬编码色值，零无效假开关。
 */
@Composable
fun ControlCenterSheet(
    visible: Boolean,
    dockEdge: ControlBallDockEdge,
    containerWidthPx: Float,
    containerHeightPx: Float,
    deviceMaxRefreshHz: Float,
    isCanvasZoomed: Boolean,
    showTelemetryPill: Boolean,
    showVirtualMousePad: Boolean,
    uiState: RemoteSessionUiState,
    controller: RemoteSessionController,
    onDismiss: () -> Unit,
    onOpenVirtualKeyboard: () -> Unit,
    onResetCanvasZoom: () -> Unit,
    onToggleTelemetryPill: (Boolean) -> Unit,
    onToggleVirtualMousePad: (Boolean) -> Unit,
    onOpenFileTransfer: () -> Unit,
    onExitSession: () -> Unit,
    modifier: Modifier = Modifier,
    onOpenPortForward: (() -> Unit)? = null,
    onMinimize: (() -> Unit)? = null,
    longPressDragEnabled: Boolean = false,
    onToggleLongPressDrag: (Boolean) -> Unit = {},
) {
    val colors = NnDeskTheme.colors
    val shapes = NnDeskTheme.shapes
    val metrics = NnDeskTheme.metrics
    val transitionMs = NnDeskTheme.motion.transitionDurationMs
    val density = LocalDensity.current
    val isLandscape = containerWidthPx >= containerHeightPx
    val maxSheetHeightDp = with(density) { (containerHeightPx * 0.84f).coerceAtLeast(240f).toDp() }
    val cutout = WindowInsets.displayCutout.asPaddingValues()
    var diagExpanded by rememberSaveable { mutableStateOf(false) }

    Box(modifier = modifier.fillMaxSize()) {
        AnimatedVisibility(
            visible = visible,
            enter = fadeIn(tween(transitionMs)),
            exit = fadeOut(tween(transitionMs)),
        ) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(colors.scrim)
                    .clickable(remember { MutableInteractionSource() }, null, onClick = onDismiss),
            )
        }

        val panelAlignment = when {
            !isLandscape -> Alignment.BottomCenter
            dockEdge == ControlBallDockEdge.LEFT -> Alignment.CenterStart
            else -> Alignment.CenterEnd
        }
        val enterAnim = when {
            !isLandscape -> slideInVertically(tween(transitionMs)) { it } + fadeIn(tween(transitionMs))
            dockEdge == ControlBallDockEdge.LEFT ->
                slideInHorizontally(tween(transitionMs)) { -it } + fadeIn(tween(transitionMs))
            else -> slideInHorizontally(tween(transitionMs)) { it } + fadeIn(tween(transitionMs))
        }
        val exitAnim = when {
            !isLandscape -> slideOutVertically(tween(transitionMs)) { it } + fadeOut(tween(transitionMs))
            dockEdge == ControlBallDockEdge.LEFT ->
                slideOutHorizontally(tween(transitionMs)) { -it } + fadeOut(tween(transitionMs))
            else -> slideOutHorizontally(tween(transitionMs)) { it } + fadeOut(tween(transitionMs))
        }

        AnimatedVisibility(
            visible = visible,
            enter = enterAnim,
            exit = exitAnim,
            modifier = Modifier.align(panelAlignment),
        ) {
            val panelShape = if (isLandscape) shapes.sheet else shapes.bottomSheet
            val sizeModifier = if (isLandscape) {
                Modifier
                    .padding(cutout)
                    .navigationBarsPadding()
                    .padding(metrics.sm)
                    .width(metrics.controlDrawerWidth)
                    .fillMaxHeight()
            } else {
                Modifier
                    .fillMaxWidth()
                    .heightIn(max = maxSheetHeightDp)
                    .navigationBarsPadding()
            }

            Column(
                modifier = sizeModifier
                    .clip(panelShape)
                    .background(colors.popupSurface)
                    .border(metrics.hairline, colors.popupBorder, panelShape)
                    .clickable(remember { MutableInteractionSource() }, null, onClick = {}),
            ) {
                // 置顶固定头栏（不随下方设置项滚走，且此时外部悬浮 HUD 已自动隐藏零重影）
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(start = metrics.lg, end = metrics.lg, top = metrics.lg, bottom = metrics.md),
                ) {
                    ControlCenterHeader(
                        uiState = uiState,
                        diagExpanded = diagExpanded,
                        onToggleDiag = {
                            val next = !diagExpanded
                            diagExpanded = next
                            if (next && uiState.linkDiagnosis == null && !uiState.linkDiagnosing) {
                                controller.runLinkDiagnosis()
                            }
                        },
                        onMinimize = onMinimize?.let { minimize -> { onDismiss(); minimize() } },
                        onExitSession = onExitSession,
                    )
                }

                HorizontalDivider(color = colors.border)

                // 下方独立滚动内容区（附 clipToBounds 与充足底部呼吸内距）
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .weight(1f, fill = false)
                        .clipToBounds()
                        .verticalScroll(rememberScrollState())
                        .padding(start = metrics.lg, end = metrics.lg, top = metrics.md, bottom = metrics.xxl),
                    verticalArrangement = Arrangement.spacedBy(metrics.md),
                ) {
                    AnimatedVisibility(
                        visible = diagExpanded,
                        enter = expandVertically(tween(transitionMs, easing = FastOutSlowInEasing)) + fadeIn(tween(transitionMs)),
                        exit = shrinkVertically(tween(transitionMs, easing = FastOutSlowInEasing)) + fadeOut(tween(transitionMs)),
                    ) {
                        LinkDiagnosisCard(
                            diagnosis = uiState.linkDiagnosis,
                            loading = uiState.linkDiagnosing,
                            title = "会话链路诊断",
                            onRunDiagnosis = controller::runLinkDiagnosis,
                            onCopyProxyRules = controller::copyTextToClipboard,
                            onCopyAiPrompt = controller::copyTextToClipboard,
                        )
                    }
                    ControlModeSegmentedSelector(
                        currentMode = uiState.interactionMode,
                        grantedFullControl = uiState.grantedFullControl,
                        onSelectMode = { mode -> controller.setInteractionMode(mode) },
                    )

                    ControlSwitchRow(
                        title = "虚拟鼠标快捷胶囊",
                        subtitle = "悬浮左键拖拽锁、平滑滚轮与右键快捷条（单手框选更顺手）",
                        checked = showVirtualMousePad,
                        enabled = uiState.canMutateRemote,
                        onCheckedChange = onToggleVirtualMousePad,
                    )

                    QuickActionMatrixSection(
                        landscapeLocked = uiState.landscapeLocked,
                        isCanvasZoomed = isCanvasZoomed,
                        canUseVirtualKeyboard = uiState.grantedFullControl,
                        canMutateRemote = uiState.canMutateRemote,
                        onVirtualKeyboard = { onDismiss(); onOpenVirtualKeyboard() },
                        onSyncClipboard = { controller.syncClipboardToRemote(); onDismiss() },
                        onOpenFileTransfer = { onDismiss(); onOpenFileTransfer() },
                        onToggleOrientation = { controller.setLandscapeLocked(!uiState.landscapeLocked) },
                        onRefreshIdr = { controller.requestIdr(); onDismiss() },
                        onResetZoom = { onResetCanvasZoom(); onDismiss() },
                        onOpenPortForward = onOpenPortForward?.let { openPf -> { onDismiss(); openPf() } },
                    )

                    HorizontalDivider(color = colors.border)

                    DisplayManagementSection(
                        uiState = uiState,
                        containerWidthPx = containerWidthPx,
                        containerHeightPx = containerHeightPx,
                        deviceMaxRefreshHz = deviceMaxRefreshHz,
                        controller = controller,
                    )

                    HorizontalDivider(color = colors.border)

                    ControlCenterQualityAndSecuritySections(
                        uiState = uiState,
                        deviceMaxRefreshHz = deviceMaxRefreshHz,
                        showTelemetryPill = showTelemetryPill,
                        controller = controller,
                        onToggleTelemetryPill = onToggleTelemetryPill,
                        onDismissSheet = onDismiss,
                        longPressDragEnabled = longPressDragEnabled,
                        onToggleLongPressDrag = onToggleLongPressDrag,
                    )
                }
            }
        }
    }
}

/**
 * 控制中心置顶连接头栏：左侧展示主机名与实时链路/分辨率指标，右侧提供次级轮廓「最小化」与危险态「退出远控」按钮。
 *
 * 约束：两个动作按钮均保证 `>= 48.dp × 48.dp` 触控热区，避免在窄抽屉（336dp）中误触断开会话。
 */
@Composable
private fun ControlCenterHeader(
    uiState: RemoteSessionUiState,
    diagExpanded: Boolean,
    onToggleDiag: () -> Unit,
    onMinimize: (() -> Unit)?,
    onExitSession: () -> Unit,
) {
    val colors = NnDeskTheme.colors
    val typography = NnDeskTheme.typography
    val shapes = NnDeskTheme.shapes
    val metrics = NnDeskTheme.metrics
    val tel = uiState.telemetry
    val fps = tel.fps.roundToInt().coerceAtLeast(0)

    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Column(
            modifier = Modifier
                .weight(1f)
                .defaultMinSize(minHeight = metrics.minTouchTarget)
                .clip(shapes.sm)
                .clickable(role = Role.Button, onClick = onToggleDiag),
            verticalArrangement = Arrangement.spacedBy(2.dp, Alignment.CenterVertically),
        ) {
            Text(uiState.peerName, style = typography.heading, color = colors.foreground, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text("${tel.pathBadgeText()} · ${tel.rttMs}ms · ${fps}fps", style = typography.monoXs, color = colors.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                text = "${uiState.videoWidth}×${uiState.videoHeight} · ${tel.codecLabel} · ${if (diagExpanded) "收起诊断 ▴" else "链路诊断 ▾"}",
                style = typography.monoXs,
                color = colors.accent,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }

        Spacer(modifier = Modifier.width(metrics.sm))

        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            if (onMinimize != null) {
                Box(
                    modifier = Modifier
                        .defaultMinSize(minWidth = metrics.minTouchTarget, minHeight = metrics.minTouchTarget)
                        .clip(shapes.ctrl)
                        .background(colors.surfaceSubtle)
                        .border(metrics.hairline, colors.borderStrong, shapes.ctrl)
                        .clickable(role = Role.Button, onClick = onMinimize)
                        .padding(horizontal = 10.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(text = "最小化", style = typography.xs, color = colors.foreground, maxLines = 1)
                }
            }

            Box(
                modifier = Modifier
                    .defaultMinSize(minWidth = metrics.minTouchTarget, minHeight = metrics.minTouchTarget)
                    .clip(shapes.ctrl)
                    .background(colors.dangerSoft)
                    .border(metrics.hairline, colors.danger.copy(alpha = 0.45f), shapes.ctrl)
                    .clickable(role = Role.Button, onClick = onExitSession)
                    .padding(horizontal = 11.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(text = "退出远控", style = typography.xs, color = colors.danger, maxLines = 1)
            }
        }
    }
}

/**
 * 四态操控模式分段选择器：指针 | 触屏 | 滚屏 | 观看。
 * 设计原因：336dp 抽屉四等分每格净宽约 72dp，二字词条在 1.5x 系统字号下依然零折行零截断；
 * 只读观看授权（`grantedFullControl == false`）时灰禁非 `VIEW_ONLY` 选项，防止误操作空转。
 */
@Composable
private fun ControlModeSegmentedSelector(
    currentMode: SessionInteractionMode,
    grantedFullControl: Boolean,
    onSelectMode: (SessionInteractionMode) -> Unit,
) {
    val colors = NnDeskTheme.colors; val typography = NnDeskTheme.typography
    val shapes = NnDeskTheme.shapes; val metrics = NnDeskTheme.metrics
    val options = listOf(
        SessionInteractionMode.POINTER to "指针",
        SessionInteractionMode.TOUCH to "触屏",
        SessionInteractionMode.SCROLL to "滚屏",
        SessionInteractionMode.VIEW_ONLY to "观看",
    )

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(shapes.ctrl)
            .background(colors.surfaceSubtle)
            .border(metrics.hairline, colors.border, shapes.ctrl)
            .padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(3.dp),
    ) {
        options.forEach { (mode, title) ->
            val selected = mode == currentMode
            val itemEnabled = grantedFullControl || mode == SessionInteractionMode.VIEW_ONLY
            Box(
                modifier = Modifier
                    .weight(1f)
                    .heightIn(min = metrics.minTouchTarget)
                    .clip(shapes.sm)
                    .background(if (selected) colors.accent else colors.surfaceSubtle)
                    .clickable(enabled = itemEnabled, role = Role.Tab) { onSelectMode(mode) }
                    .padding(horizontal = 2.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    text = title,
                    style = typography.xs,
                    color = when {
                        !itemEnabled -> colors.subtle
                        selected -> colors.primaryForeground
                        else -> colors.foreground
                    },
                    maxLines = 1,
                    softWrap = false,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}
