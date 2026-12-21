// @author kongweiguang
package com.nndesk.mobile.ui.components

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.nndesk.mobile.R
import com.nndesk.mobile.bridge.DeviceOsKind
import com.nndesk.mobile.theme.NnDeskTheme

/**
 * NN 品牌徽标组件（与桌面版图标一致），复用矢量真值 `ic_nndesk_logo`。
 */
@Composable
fun NnDeskBrandMark(
    size: Dp = 24.dp,
    modifier: Modifier = Modifier,
) {
    Image(
        painter = painterResource(id = R.drawable.ic_nndesk_logo),
        contentDescription = "nnDesk",
        modifier = modifier.size(size),
    )
}

/**
 * 原创几何操作系统图标（Windows 蓝四宫格、macOS 极简显示器轮廓、Linux 暖橙命令行符号 `>_`）。
 * 离线态自动降饱和为 `osOffline`，零第三方版权风险且零硬编码色值。
 */
@Composable
fun DeviceOsBadge(
    os: DeviceOsKind,
    online: Boolean,
    size: Dp = 36.dp,
    modifier: Modifier = Modifier,
) {
    val colors = NnDeskTheme.colors
    val tint = if (!online) {
        colors.osOffline
    } else {
        when (os) {
            DeviceOsKind.WINDOWS -> colors.osWindows
            DeviceOsKind.MACOS -> if (colors.isDark) colors.foreground else colors.osMacos
            DeviceOsKind.LINUX -> colors.osLinux
            DeviceOsKind.UNKNOWN -> colors.muted
        }
    }

    Box(
        modifier = modifier
            .size(size)
            .clip(NnDeskTheme.shapes.ctrl)
            .background(colors.surfaceSubtle)
            .border(1.dp, colors.border, NnDeskTheme.shapes.ctrl),
        contentAlignment = Alignment.Center,
    ) {
        Canvas(modifier = Modifier.size(size * 0.52f)) {
            val w = this.size.width
            val h = this.size.height
            when (os) {
                DeviceOsKind.WINDOWS -> {
                    val gap = w * 0.11f
                    val cellW = (w - gap) / 2f
                    val cellH = (h - gap) / 2f
                    val r = CornerRadius(w * 0.08f, w * 0.08f)
                    drawRoundRect(tint, Offset(0f, 0f), Size(cellW, cellH), r)
                    drawRoundRect(tint, Offset(cellW + gap, 0f), Size(cellW, cellH), r)
                    drawRoundRect(tint, Offset(0f, cellH + gap), Size(cellW, cellH), r)
                    drawRoundRect(tint, Offset(cellW + gap, cellH + gap), Size(cellW, cellH), r)
                }

                DeviceOsKind.MACOS -> {
                    val stroke = Stroke(width = w * 0.11f, cap = StrokeCap.Round, join = StrokeJoin.Round)
                    val screenH = h * 0.68f
                    drawRoundRect(
                        color = tint,
                        topLeft = Offset(w * 0.06f, h * 0.06f),
                        size = Size(w * 0.88f, screenH),
                        cornerRadius = CornerRadius(w * 0.12f, w * 0.12f),
                        style = stroke,
                    )
                    drawLine(
                        color = tint,
                        start = Offset(w * 0.5f, h * 0.74f),
                        end = Offset(w * 0.5f, h * 0.92f),
                        strokeWidth = w * 0.11f,
                        cap = StrokeCap.Round,
                    )
                    drawLine(
                        color = tint,
                        start = Offset(w * 0.28f, h * 0.92f),
                        end = Offset(w * 0.72f, h * 0.92f),
                        strokeWidth = w * 0.11f,
                        cap = StrokeCap.Round,
                    )
                }

                DeviceOsKind.LINUX -> {
                    val strokeWidth = w * 0.12f
                    val chevron = Path().apply {
                        moveTo(w * 0.14f, h * 0.26f)
                        lineTo(w * 0.46f, h * 0.52f)
                        lineTo(w * 0.14f, h * 0.78f)
                    }
                    drawPath(
                        path = chevron,
                        color = tint,
                        style = Stroke(width = strokeWidth, cap = StrokeCap.Round, join = StrokeJoin.Round),
                    )
                    drawLine(
                        color = tint,
                        start = Offset(w * 0.54f, h * 0.78f),
                        end = Offset(w * 0.88f, h * 0.78f),
                        strokeWidth = strokeWidth,
                        cap = StrokeCap.Round,
                    )
                }

                DeviceOsKind.UNKNOWN -> {
                    val stroke = Stroke(width = w * 0.11f, cap = StrokeCap.Round)
                    drawRoundRect(
                        color = tint,
                        topLeft = Offset(w * 0.1f, h * 0.15f),
                        size = Size(w * 0.8f, h * 0.7f),
                        cornerRadius = CornerRadius(w * 0.12f, w * 0.12f),
                        style = stroke,
                    )
                }
            }
        }
    }
}
