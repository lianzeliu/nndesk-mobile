// @author kongweiguang
package com.nndesk.mobile.theme

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Immutable
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/**
 * 统一过渡时长常量（`140ms`），严格对齐 `design-mobile.md` §2.4 动效预算。
 */
const val UI_TRANSITION_DURATION_MS: Int = 140

/**
 * 悬浮球闲置半隐延迟毫秒数（`3000ms`），对齐 `design-mobile.md` §2.4。
 */
const val CONTROL_BALL_IDLE_DELAY_MS: Long = 3_000L

/**
 * 字号与排版层级定义源：无衬线 UI 文本与等宽票据/遥测文本统一由此读取。
 */
@Immutable
data class NnDeskTypography(
    val micro: TextStyle,
    val xs: TextStyle,
    val sm: TextStyle,
    val smMedium: TextStyle,
    val body: TextStyle,
    val bodyMedium: TextStyle,
    val heading: TextStyle,
    val title: TextStyle,
    val monoXs: TextStyle,
    val monoSm: TextStyle,
    val monoBody: TextStyle,
) {
    companion object {
        /**
         * 构造标准移动端排版令牌：无衬线正文兼顾中文清晰度，等宽字体开启 `tnum` 防跳动。
         */
        fun default(): NnDeskTypography = NnDeskTypography(
            micro = TextStyle(
                fontFamily = FontFamily.SansSerif,
                fontWeight = FontWeight.Medium,
                fontSize = 11.sp,
                lineHeight = 14.sp,
            ),
            xs = TextStyle(
                fontFamily = FontFamily.SansSerif,
                fontWeight = FontWeight.Normal,
                fontSize = 12.sp,
                lineHeight = 16.sp,
            ),
            sm = TextStyle(
                fontFamily = FontFamily.SansSerif,
                fontWeight = FontWeight.Normal,
                fontSize = 13.sp,
                lineHeight = 18.sp,
            ),
            smMedium = TextStyle(
                fontFamily = FontFamily.SansSerif,
                fontWeight = FontWeight.Medium,
                fontSize = 13.sp,
                lineHeight = 18.sp,
            ),
            body = TextStyle(
                fontFamily = FontFamily.SansSerif,
                fontWeight = FontWeight.Normal,
                fontSize = 14.sp,
                lineHeight = 20.sp,
            ),
            bodyMedium = TextStyle(
                fontFamily = FontFamily.SansSerif,
                fontWeight = FontWeight.Medium,
                fontSize = 14.sp,
                lineHeight = 20.sp,
            ),
            heading = TextStyle(
                fontFamily = FontFamily.SansSerif,
                fontWeight = FontWeight.SemiBold,
                fontSize = 16.sp,
                lineHeight = 22.sp,
            ),
            title = TextStyle(
                fontFamily = FontFamily.SansSerif,
                fontWeight = FontWeight.SemiBold,
                fontSize = 20.sp,
                lineHeight = 26.sp,
            ),
            monoXs = TextStyle(
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Normal,
                fontSize = 11.sp,
                lineHeight = 15.sp,
                fontFeatureSettings = "tnum",
            ),
            monoSm = TextStyle(
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Medium,
                fontSize = 13.sp,
                lineHeight = 18.sp,
                fontFeatureSettings = "tnum",
            ),
            monoBody = TextStyle(
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.SemiBold,
                fontSize = 15.sp,
                lineHeight = 20.sp,
                fontFeatureSettings = "tnum",
            ),
        )
    }
}

/**
 * 圆角体系定义源，保持卡片外框（`12.dp`）与内嵌预览区（`10.dp`）同心圆角协调。
 */
@Immutable
data class NnDeskShapes(
    val sm: RoundedCornerShape = RoundedCornerShape(6.dp),
    val ctrl: RoundedCornerShape = RoundedCornerShape(8.dp),
    val panel: RoundedCornerShape = RoundedCornerShape(10.dp),
    val card: RoundedCornerShape = RoundedCornerShape(12.dp),
    val sheet: RoundedCornerShape = RoundedCornerShape(20.dp),
    val bottomSheet: RoundedCornerShape = RoundedCornerShape(topStart = 20.dp, topEnd = 20.dp),
    val pill: RoundedCornerShape = RoundedCornerShape(999.dp),
)

/**
 * 间距与触控热区预算令牌，强制可交互元素满足移动端 `48.dp` 最小触控基准。
 */
@Immutable
data class NnDeskSpacing(
    val xxs: Dp = 2.dp,
    val xs: Dp = 4.dp,
    val sm: Dp = 8.dp,
    val md: Dp = 12.dp,
    val lg: Dp = 16.dp,
    val xl: Dp = 20.dp,
    val xxl: Dp = 24.dp,
    val hairline: Dp = 1.dp,
    val topBarHeight: Dp = 56.dp,
    val bottomBarHeight: Dp = 64.dp,
    val minTouchTarget: Dp = 48.dp,
    val shortcutBarHeight: Dp = 42.dp,
    val controlBallVisualSize: Dp = 44.dp,
    val controlDrawerWidth: Dp = 336.dp,
    val fileDrawerWidth: Dp = 380.dp,
    val consoleMaxWidth: Dp = 600.dp,
)

/**
 * 动效时长与系统减动效门禁令牌。
 */
@Immutable
data class NnDeskMotion(
    val reduceMotion: Boolean = false,
) {
    /**
     * 返回尊重用户与系统减动效偏好的过渡毫秒数（启用减动效时立即跳变 `0ms`）。
     */
    val transitionDurationMs: Int
        get() = if (reduceMotion) 0 else UI_TRANSITION_DURATION_MS
}
