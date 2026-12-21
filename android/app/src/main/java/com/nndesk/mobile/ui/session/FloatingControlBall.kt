// @author kongweiguang
package com.nndesk.mobile.ui.session

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import com.nndesk.mobile.bridge.SessionInteractionMode
import com.nndesk.mobile.bridge.SessionLifecyclePhase
import com.nndesk.mobile.bridge.SessionTelemetryUi
import com.nndesk.mobile.bridge.TransportPathUi
import com.nndesk.mobile.theme.CONTROL_BALL_IDLE_DELAY_MS
import com.nndesk.mobile.theme.NnDeskTheme
import kotlin.math.roundToInt
import kotlinx.coroutines.delay

/**
 * 悬浮球贴边吸附侧枚举（决定松手吸附边与控制中心横屏侧滑抽屉弹出方向）。
 */
enum class ControlBallDockEdge {
    LEFT,
    RIGHT,
}

/**
 * 贴边半透明可吸附悬浮球与微胶囊（`FloatingControlBall`，复用桌面版 NN 图标）：
 * - 内部采用 `Canvas` 1:1 矢量绘制 **NN 品牌徽标**（观看模式切换为琥珀安全锁）；
 * - 活跃展开态一体化呈现 `[NN 徽标 · ● 4ms]` 信号微胶囊，闲置 `3000ms` 自动收拢为紧凑圆球、降透至 `0.48f` 并轻收 `10.dp`；
 * - 当 `ControlCenterSheet` 或外部工具抽屉打开（[hiddenByOverlay] 为 `true`）时自动平滑隐藏，彻底根除抽屉背景透底重影。
 */
@Composable
fun FloatingControlBall(
    containerWidthPx: Float,
    containerHeightPx: Float,
    dockEdge: ControlBallDockEdge,
    verticalFraction: Float,
    interactionMode: SessionInteractionMode,
    phase: SessionLifecyclePhase,
    telemetry: SessionTelemetryUi,
    controlCenterOpen: Boolean,
    onDockChanged: (ControlBallDockEdge, Float) -> Unit,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    hiddenByOverlay: Boolean = false,
) {
    if (containerWidthPx <= 0f || containerHeightPx <= 0f) return
    if (controlCenterOpen || hiddenByOverlay) return

    val colors = NnDeskTheme.colors
    val typography = NnDeskTheme.typography
    val shapes = NnDeskTheme.shapes
    val metrics = NnDeskTheme.metrics
    val transitionMs = NnDeskTheme.motion.transitionDurationMs
    val density = LocalDensity.current
    val layoutDirection = LocalLayoutDirection.current

    val cutoutPadding = WindowInsets.displayCutout.asPaddingValues()
    val safeLeftPx = with(density) {
        (cutoutPadding.calculateLeftPadding(layoutDirection) + 6.dp).toPx()
    }
    val safeRightPx = with(density) {
        (cutoutPadding.calculateRightPadding(layoutDirection) + 6.dp).toPx()
    }
    val safeTopPx = with(density) { (cutoutPadding.calculateTopPadding() + 10.dp).toPx() }
    val safeBottomPx = with(density) { (cutoutPadding.calculateBottomPadding() + 10.dp).toPx() }
    val minTouchPx = with(density) { metrics.minTouchTarget.toPx() }
    val initialExpandedWidthPx = with(density) { 94.dp.toPx() }

    var isDragging by remember { mutableStateOf(false) }
    var dragRawX by remember { mutableFloatStateOf(0f) }
    var dragRawY by remember { mutableFloatStateOf(0f) }
    var interactionTick by remember { mutableIntStateOf(0) }
    var isIdleDimmed by remember { mutableStateOf(false) }
    var measuredWidthPx by remember { mutableFloatStateOf(initialExpandedWidthPx) }

    LaunchedEffect(interactionTick, isDragging, interactionMode) {
        if (isDragging) {
            isIdleDimmed = false
        } else {
            isIdleDimmed = false
            delay(CONTROL_BALL_IDLE_DELAY_MS)
            isIdleDimmed = true
        }
    }

    val showIntegratedLatency = !isIdleDimmed && phase == SessionLifecyclePhase.STREAMING
    val effectiveHitWidthPx = measuredWidthPx.coerceAtLeast(minTouchPx)

    val minX = safeLeftPx
    val maxX = (containerWidthPx - safeRightPx - effectiveHitWidthPx).coerceAtLeast(minX)
    val minY = safeTopPx
    val maxY = (containerHeightPx - safeBottomPx - minTouchPx).coerceAtLeast(minY)

    val dockedTargetX = if (dockEdge == ControlBallDockEdge.LEFT) minX else maxX
    val dockedTargetY = (minY + (maxY - minY) * verticalFraction.coerceIn(0.05f, 0.92f))
        .coerceIn(minY, maxY)

    // 经 rememberUpdatedState 供单一长驻 pointerInput(Unit) 协程实时读取，防止闲置胶囊展开更新 maxX 导致第 2 帧自杀取消
    val latestMinX = rememberUpdatedState(minX)
    val latestMaxX = rememberUpdatedState(maxX)
    val latestMinY = rememberUpdatedState(minY)
    val latestMaxY = rememberUpdatedState(maxY)
    val latestDockedX = rememberUpdatedState(dockedTargetX)
    val latestDockedY = rememberUpdatedState(dockedTargetY)
    val latestHitWidthPx = rememberUpdatedState(effectiveHitWidthPx)
    val latestContainerWidthPx = rememberUpdatedState(containerWidthPx)
    val latestOnDockChanged = rememberUpdatedState(onDockChanged)

    val animatedSnapX by animateFloatAsState(
        targetValue = if (isDragging) dragRawX else dockedTargetX,
        animationSpec = tween(durationMillis = if (isDragging) 0 else transitionMs, easing = FastOutSlowInEasing),
        label = "ballSnapX",
    )
    val animatedSnapY by animateFloatAsState(
        targetValue = if (isDragging) dragRawY else dockedTargetY,
        animationSpec = tween(durationMillis = if (isDragging) 0 else transitionMs, easing = FastOutSlowInEasing),
        label = "ballSnapY",
    )
    val ballAlpha by animateFloatAsState(
        targetValue = if (isIdleDimmed) 0.48f else 0.96f,
        animationSpec = tween(durationMillis = transitionMs),
        label = "ballAlpha",
    )
    val tuckOffsetDp by animateDpAsState(
        targetValue = when {
            !isIdleDimmed || isDragging -> 0.dp
            dockEdge == ControlBallDockEdge.LEFT -> (-10).dp
            else -> 10.dp
        },
        animationSpec = tween(durationMillis = transitionMs),
        label = "ballTuckOffset",
    )

    val linkDotColor = when {
        phase == SessionLifecyclePhase.RECONNECTING || phase == SessionLifecyclePhase.FAILED ->
            colors.danger
        telemetry.path == TransportPathUi.RELAY || telemetry.rttMs >= 100 -> colors.warning
        telemetry.path == TransportPathUi.DIRECT_LAN || telemetry.path == TransportPathUi.DIRECT_WAN ->
            colors.successDot
        else -> colors.warning
    }

    Box(
        modifier = modifier
            .offset {
                IntOffset(
                    x = (animatedSnapX + with(density) { tuckOffsetDp.toPx() }).roundToInt(),
                    y = animatedSnapY.roundToInt(),
                )
            }
            .heightIn(min = metrics.minTouchTarget)
            .onSizeChanged { sz ->
                if (sz.width > 0) {
                    measuredWidthPx = sz.width.toFloat()
                }
            }
            .alpha(ballAlpha)
            .semantics { contentDescription = "打开远控控制中心" }
            .pointerInput(Unit) {
                try {
                    detectDragGestures(
                        onDragStart = {
                            interactionTick++
                            dragRawX = latestDockedX.value
                            dragRawY = latestDockedY.value
                            isDragging = true
                        },
                        onDrag = { change, dragAmount ->
                            change.consume()
                            dragRawX = (dragRawX + dragAmount.x).coerceIn(latestMinX.value, latestMaxX.value)
                            dragRawY = (dragRawY + dragAmount.y).coerceIn(latestMinY.value, latestMaxY.value)
                        },
                        onDragEnd = {
                            isDragging = false
                            interactionTick++
                            val center = dragRawX + latestHitWidthPx.value * 0.5f
                            val nextEdge = if (center < latestContainerWidthPx.value * 0.5f) {
                                ControlBallDockEdge.LEFT
                            } else {
                                ControlBallDockEdge.RIGHT
                            }
                            val spanY = (latestMaxY.value - latestMinY.value).coerceAtLeast(1f)
                            val nextFrac = ((dragRawY - latestMinY.value) / spanY).coerceIn(0.05f, 0.92f)
                            latestOnDockChanged.value(nextEdge, nextFrac)
                        },
                        onDragCancel = {
                            isDragging = false
                            interactionTick++
                        },
                    )
                } finally {
                    isDragging = false
                }
            }
            .clickable(role = Role.Button) {
                interactionTick++
                onClick()
            },
        contentAlignment = Alignment.Center,
    ) {
        Box {
            Row(
                modifier = Modifier
                    .height(40.dp)
                    .clip(shapes.pill)
                    .background(colors.controlBallSurface)
                    .border(metrics.hairline, colors.controlBallBorder, shapes.pill)
                    .padding(
                        start = 6.dp,
                        end = if (showIntegratedLatency) 10.dp else 6.dp,
                    ),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                if (interactionMode == SessionInteractionMode.VIEW_ONLY) {
                    AmberViewOnlyLockBadge(size = 28.dp)
                } else {
                    NnDesk2BGeometricBadge(size = 28.dp)
                }

                AnimatedVisibility(
                    visible = showIntegratedLatency,
                    enter = fadeIn(tween(transitionMs)),
                    exit = fadeOut(tween(transitionMs)),
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        Box(
                            modifier = Modifier
                                .size(6.5.dp)
                                .clip(shapes.pill)
                                .background(linkDotColor),
                        )
                        Text(
                            text = "${telemetry.rttMs.coerceAtLeast(1)}ms",
                            style = typography.monoXs,
                            color = colors.controlBallForeground,
                            maxLines = 1,
                        )
                    }
                }
            }

            if (!showIntegratedLatency) {
                Box(
                    modifier = Modifier
                        .align(Alignment.BottomEnd)
                        .padding(1.dp)
                        .size(8.5.dp)
                        .clip(shapes.pill)
                        .background(linkDotColor)
                        .border(metrics.hairline, colors.videoCanvasBackdrop, shapes.pill),
                )
            }
        }
    }
}

/**
 * 使用 `Canvas` 复刻桌面版 **NN 品牌图标**（几何量自 `nndesk-256.png`，128 坐标系）：
 * 零位图失真，零硬编码色值，全部取自 `NnDeskTheme.colors` 语义令牌。
 */
@Composable
internal fun NnDesk2BGeometricBadge(
    size: Dp,
    modifier: Modifier = Modifier,
) {
    val colors = NnDeskTheme.colors
    Canvas(modifier = modifier.size(size)) {
        val w = this.size.width
        val h = this.size.height
        val s = minOf(w, h) / 128f

        val bgPath = Path().apply {
            moveTo(64f * s, 6f * s)
            cubicTo(101f * s, 6f * s, 122f * s, 27f * s, 122f * s, 64f * s)
            cubicTo(122f * s, 101f * s, 101f * s, 122f * s, 64f * s, 122f * s)
            cubicTo(27f * s, 122f * s, 6f * s, 101f * s, 6f * s, 64f * s)
            cubicTo(6f * s, 27f * s, 27f * s, 6f * s, 64f * s, 6f * s)
            close()
        }
        drawPath(
            path = bgPath,
            brush = Brush.verticalGradient(
                colors = listOf(colors.primaryForeground, colors.hudForeground),
                startY = 6f * s,
                endY = 122f * s,
            ),
        )
        drawPath(
            path = bgPath,
            color = colors.darkForeground.copy(alpha = 0.12f),
            style = Stroke(width = (1.8f * s).coerceAtLeast(1f)),
        )

        val nnPath = Path().apply {
            moveTo(27.8f * s, 84.5f * s)
            lineTo(27.8f * s, 43f * s)
            lineTo(57.5f * s, 84.5f * s)
            lineTo(57.5f * s, 43f * s)
            moveTo(70.5f * s, 84.5f * s)
            lineTo(70.5f * s, 43f * s)
            lineTo(100.3f * s, 84.5f * s)
            lineTo(100.3f * s, 43f * s)
        }
        drawPath(
            path = nnPath,
            brush = Brush.horizontalGradient(
                colors = listOf(colors.accent, colors.osWindows),
                startX = 23f * s,
                endX = 105f * s,
            ),
            style = Stroke(width = 9.5f * s, cap = StrokeCap.Round, join = StrokeJoin.Round),
        )
    }
}

@Composable
private fun AmberViewOnlyLockBadge(size: Dp) {
    val colors = NnDeskTheme.colors
    val shapes = NnDeskTheme.shapes
    val metrics = NnDeskTheme.metrics

    Box(
        modifier = Modifier
            .size(size)
            .clip(shapes.pill)
            .background(colors.warningSoft)
            .border(metrics.hairline, colors.warning.copy(alpha = 0.55f), shapes.pill),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            imageVector = Icons.Outlined.Lock,
            contentDescription = "观看模式已锁定",
            tint = colors.warning,
            modifier = Modifier.size(16.dp),
        )
    }
}
