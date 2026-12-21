// @author kongweiguang
package com.nndesk.mobile.theme

import android.graphics.Bitmap
import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import com.nndesk.mobile.bridge.RemoteAppCategoryUi

/**
 * 外观主题三态偏好，与桌面端 `ThemePreference` 保持 1:1 语义一致。
 */
enum class NnDeskThemeMode {
    SYSTEM,
    LIGHT,
    DARK,
}

/**
 * NNDesk 移动端唯一语义颜色集合。
 *
 * 工程铁律：全仓 Android 视图、组件与画布严禁散落硬编码 `Color(0x...)`，
 * 所有色彩（含 OS 几何图标、性能 HUD、0ms 本地光标）
 * 均集中在本文件定义并通过 [NnDeskTheme.colors] 读取。
 */
@Immutable
data class NnDeskColorScheme(
    val isDark: Boolean,
    val background: Color,
    val sidebar: Color,
    val surface: Color,
    val surfaceSubtle: Color,
    val hover: Color,
    val selected: Color,
    val foreground: Color,
    val muted: Color,
    val subtle: Color,
    val border: Color,
    val borderStrong: Color,
    val accent: Color,
    val accentHover: Color,
    val accentSoft: Color,
    val primaryForeground: Color,
    val darkForeground: Color,
    val success: Color,
    val successDot: Color,
    val successPillBg: Color,
    val successPillBorder: Color,
    val warning: Color,
    val warningSoft: Color,
    val danger: Color,
    val dangerSoft: Color,
    val popupSurface: Color,
    val popupBorder: Color,
    val scrim: Color,
    val videoCanvasBackdrop: Color,
    val hudSurface: Color,
    val hudBorder: Color,
    val hudForeground: Color,
    val hudAccent: Color,
    val controlBallSurface: Color,
    val controlBallBorder: Color,
    val controlBallForeground: Color,
    val cursorFill: Color,
    val cursorStroke: Color,
    val osWindows: Color,
    val osMacos: Color,
    val osLinux: Color,
    val osOffline: Color,
    val appTileBrowser: Color,
    val appTileConsole: Color,
    val appTileCode: Color,
    val appTileGame: Color,
    val appTileExplorer: Color,
    val appTileOffice: Color,
    val appTileMedia: Color,
    val appTileChat: Color,
    val appTileSystem: Color,
) {
    /** 主色按钮按压态别名，对齐 `design-mobile.md` §2.2。 */
    val accentPressed: Color
        get() = accentHover

    /**
     * 按设备在线与否返回状态胶囊背景色与前景色对，避免业务视图散落分支判断。
     */
    fun statusPillColors(online: Boolean): Pair<Color, Color> =
        if (online) {
            successPillBg to success
        } else {
            hover to subtle
        }

    /**
     * 按远端应用分类返回「快速启动」圆角图标底色与前景矢量色，零业务侧色值字面量。
     */
    fun remoteAppIconColors(category: RemoteAppCategoryUi): Pair<Color, Color> =
        when (category) {
            RemoteAppCategoryUi.BROWSER -> appTileBrowser to primaryForeground
            RemoteAppCategoryUi.TERMINAL -> appTileConsole to hudAccent
            RemoteAppCategoryUi.CODE_IDE -> appTileCode to primaryForeground
            RemoteAppCategoryUi.GAME -> appTileGame to primaryForeground
            RemoteAppCategoryUi.FILE_EXPLORER -> appTileExplorer to primaryForeground
            RemoteAppCategoryUi.OFFICE_DOC -> appTileOffice to primaryForeground
            RemoteAppCategoryUi.MEDIA_CREATIVE -> appTileMedia to primaryForeground
            RemoteAppCategoryUi.CHAT_SOCIAL -> appTileChat to primaryForeground
            RemoteAppCategoryUi.SYSTEM_TOOL -> appTileSystem to primaryForeground
            RemoteAppCategoryUi.GENERIC_APP -> accent to primaryForeground
        }
}

/**
 * 全仓唯一色板字面量定义源与光标像素转换工具，严格对齐桌面端 `palette.rs` 与 `design.md` §3.1。
 */
object NnDeskPalette {

    /**
     * 构造浅色模式语义色板，严格对齐 `design.md` §3.1 浅色标准。
     */
    fun light(): NnDeskColorScheme {
        val accent = Color(0xFF2563EB)
        val warning = Color(0xFFD97706)
        val danger = Color(0xFFDC2626)
        val white = Color(0xFFFFFFFF)
        val slate900 = Color(0xFF0F172A)
        val hudBase = Color(0xFF0A0C10)

        return NnDeskColorScheme(
            isDark = false,
            background = white,
            sidebar = Color(0xFFF5F6F8),
            surface = white,
            surfaceSubtle = Color(0xFFF7F8FA),
            hover = Color(0xFFECEFF4),
            selected = Color(0xFFE6EBF4),
            foreground = Color(0xFF14181F),
            muted = Color(0xFF5C6675),
            subtle = Color(0xFF8A94A6),
            border = Color(0xFFE5E8EE),
            borderStrong = Color(0xFFD5DBE5),
            accent = accent,
            accentHover = Color(0xFF1D4ED8),
            accentSoft = accent.copy(alpha = 0.10f),
            primaryForeground = white,
            darkForeground = Color(0xFF0B0E14),
            success = Color(0xFF167348),
            successDot = Color(0xFF22C55E),
            successPillBg = Color(0x1F167348),
            successPillBorder = Color(0x39167348),
            warning = warning,
            warningSoft = warning.copy(alpha = 0.12f),
            danger = danger,
            dangerSoft = danger.copy(alpha = 0.08f),
            popupSurface = white.copy(alpha = 0.96f),
            popupBorder = Color(0xFFD5DBE5),
            scrim = slate900.copy(alpha = 0.28f),
            videoCanvasBackdrop = Color(0xFF000000),
            hudSurface = Color(0xC70A0C10),
            hudBorder = white.copy(alpha = 0.14f),
            hudForeground = Color(0xFFF8FAFC),
            hudAccent = Color(0xFF4ADE80),
            controlBallSurface = Color(0xC70A0C10),
            controlBallBorder = white.copy(alpha = 0.22f),
            controlBallForeground = Color(0xFFF8FAFC),
            cursorFill = white,
            cursorStroke = slate900,
            osWindows = Color(0xFF1D74F5),
            osMacos = Color(0xFF27272A),
            osLinux = Color(0xFFEA580C),
            osOffline = Color(0xFF9CA3AF),
            appTileBrowser = Color(0xFF0284C7),
            appTileConsole = Color(0xFF1E293B),
            appTileCode = Color(0xFF4F46E5),
            appTileGame = Color(0xFFE11D48),
            appTileExplorer = Color(0xFFD97706),
            appTileOffice = Color(0xFF2563EB),
            appTileMedia = Color(0xFF7C3AED),
            appTileChat = Color(0xFF059669),
            appTileSystem = Color(0xFF0D9488),
        )
    }

    /**
     * 构造深色模式语义色板，严格对齐 `design.md` §3.1 深色标准。
     */
    fun dark(): NnDeskColorScheme {
        val accent = Color(0xFF3B82F6)
        val warning = Color(0xFFF59E0B)
        val danger = Color(0xFFF87171)
        val white = Color(0xFFFFFFFF)
        val black = Color(0xFF000000)
        val slate900 = Color(0xFF0F172A)
        val hudBase = Color(0xFF0A0C10)

        return NnDeskColorScheme(
            isDark = true,
            background = Color(0xFF161920),
            sidebar = Color(0xFF12151B),
            surface = Color(0xFF1C2029),
            surfaceSubtle = Color(0xFF181B23),
            hover = Color(0xFF252A36),
            selected = Color(0xFF232D40),
            foreground = Color(0xFFEDF1F7),
            muted = Color(0xFF9AA4B5),
            subtle = Color(0xFF6C7588),
            border = Color(0xFF262B36),
            borderStrong = Color(0xFF343B4A),
            accent = accent,
            accentHover = Color(0xFF60A5FA),
            accentSoft = accent.copy(alpha = 0.16f),
            primaryForeground = white,
            darkForeground = Color(0xFF0B0E14),
            success = Color(0xFF22C55E),
            successDot = Color(0xFF22C55E),
            successPillBg = Color(0x2922C55E),
            successPillBorder = Color(0x4722C55E),
            warning = warning,
            warningSoft = warning.copy(alpha = 0.16f),
            danger = danger,
            dangerSoft = danger.copy(alpha = 0.12f),
            popupSurface = Color(0xFF1A1E27).copy(alpha = 0.96f),
            popupBorder = Color(0xFF343B4A),
            scrim = black.copy(alpha = 0.48f),
            videoCanvasBackdrop = black,
            hudSurface = Color(0xC70A0C10),
            hudBorder = white.copy(alpha = 0.14f),
            hudForeground = Color(0xFFF8FAFC),
            hudAccent = Color(0xFF4ADE80),
            controlBallSurface = Color(0xC70A0C10),
            controlBallBorder = white.copy(alpha = 0.22f),
            controlBallForeground = Color(0xFFF8FAFC),
            cursorFill = white,
            cursorStroke = slate900,
            osWindows = Color(0xFF1D74F5),
            osMacos = Color(0xFF3F3F46),
            osLinux = Color(0xFFEA580C),
            osOffline = Color(0xFF6B7280),
            appTileBrowser = Color(0xFF0369A1),
            appTileConsole = Color(0xFF0F172A),
            appTileCode = Color(0xFF4338CA),
            appTileGame = Color(0xFFBE123C),
            appTileExplorer = Color(0xFFB45309),
            appTileOffice = Color(0xFF1D4ED8),
            appTileMedia = Color(0xFF6D28D9),
            appTileChat = Color(0xFF047857),
            appTileSystem = Color(0xFF0F766E),
        )
    }

    /**
     * 按最终深浅布尔标志返回对应语义色板。
     */
    fun resolve(dark: Boolean): NnDeskColorScheme = if (dark) dark() else light()

    /**
     * 将 RGBA 字节打包为 Android `ARGB_8888` 像素整型，供远端自定义光标位图解码复用。
     */
    fun packCursorArgb(r: Int, g: Int, b: Int, a: Int): Int =
        ((a and 0xFF) shl 24) or
            ((r and 0xFF) shl 16) or
            ((g and 0xFF) shl 8) or
            (b and 0xFF)

    /**
     * 将协议层 `CursorShapeUpdate` 的 RGBA32 原始像素数组安全转换为 Compose [ImageBitmap]。
     * 尺寸为空或字节长度不匹配时返回 `null`，由调用方优雅回退本地矢量光标。
     */
    fun rgbaBytesToImageBitmap(rgbaBytes: ByteArray, width: Int, height: Int): ImageBitmap? {
        if (width <= 0 || height <= 0) return null
        val pixelCount = width.toLong() * height.toLong()
        if (pixelCount <= 0L || pixelCount > 512L * 512L) return null
        val expectedBytes = (pixelCount * 4L).toInt()
        if (rgbaBytes.size < expectedBytes) return null

        val argbPixels = IntArray(pixelCount.toInt())
        var byteOffset = 0
        for (i in argbPixels.indices) {
            val r = rgbaBytes[byteOffset].toInt() and 0xFF
            val g = rgbaBytes[byteOffset + 1].toInt() and 0xFF
            val b = rgbaBytes[byteOffset + 2].toInt() and 0xFF
            val a = rgbaBytes[byteOffset + 3].toInt() and 0xFF
            argbPixels[i] = packCursorArgb(r, g, b, a)
            byteOffset += 4
        }
        val bitmap = Bitmap.createBitmap(argbPixels, width, height, Bitmap.Config.ARGB_8888)
        return bitmap.asImageBitmap()
    }
}
