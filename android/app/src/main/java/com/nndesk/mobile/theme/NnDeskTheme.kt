// @author kongweiguang
package com.nndesk.mobile.theme

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.res.Configuration
import android.os.Build
import android.view.View
import android.view.ViewTreeObserver
import android.view.Window
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat

val LocalNnDeskColors = staticCompositionLocalOf { NnDeskPalette.light() }
val LocalNnDeskTypography = staticCompositionLocalOf { NnDeskTypography.default() }
val LocalNnDeskShapes = staticCompositionLocalOf { NnDeskShapes() }
val LocalNnDeskSpacing = staticCompositionLocalOf { NnDeskSpacing() }
val LocalNnDeskMotion = staticCompositionLocalOf { NnDeskMotion() }

/**
 * NNDesk 统一主题入口，向全应用注入语义色板、字号、圆角、间距与动效预算，并同步映射到 Material3。
 *
 * 系统栏对比度根治机制：
 * 1. 先从宿主原始 `LocalConfiguration` 读取真实系统深色状态，计算应用级最终 `isDark`；
 * 2. 向子树注入修正 `UI_MODE_NIGHT_MASK` 后的 `LocalConfiguration`，确保 Material3 `ModalBottomSheet`
 *    与 `Dialog` 创建独立子窗口时同样按应用内 `isDark` 翻转状态栏图标明暗；
 * 3. 通过 `LocalView.current` + `SideEffect` + 窗口焦点监听同步 `WindowInsetsControllerCompat` 的
 *    `isAppearanceLightStatusBars = !isDark` 与 `isAppearanceLightNavigationBars = !isDark`，
 *    仅翻转图标前景色标志而不调用 `show()`，完全兼容横屏远控会话沉浸式隐藏系统栏态。
 */
@Composable
fun NnDeskTheme(
    themeMode: NnDeskThemeMode = NnDeskThemeMode.SYSTEM,
    content: @Composable () -> Unit,
) {
    val outerConfiguration = LocalConfiguration.current
    val systemDark = isSystemInDarkTheme()
    val isDark = resolveIsDarkTheme(themeMode, systemDark)
    val colors = remember(isDark) { NnDeskPalette.resolve(isDark) }
    val typography = remember { NnDeskTypography.default() }
    val shapes = remember { NnDeskShapes() }
    val spacing = remember { NnDeskSpacing() }

    val themedConfiguration = remember(outerConfiguration, isDark) {
        Configuration(outerConfiguration).apply {
            val nightFlag = if (isDark) {
                Configuration.UI_MODE_NIGHT_YES
            } else {
                Configuration.UI_MODE_NIGHT_NO
            }
            uiMode = (uiMode and Configuration.UI_MODE_NIGHT_MASK.inv()) or nightFlag
        }
    }

    val motion = remember { NnDeskMotion() }

    val view = LocalView.current
    if (!view.isInEditMode) {
        SideEffect {
            syncWindowSystemBarAppearance(view = view, isDark = isDark)
        }
        DisposableEffect(view, isDark) {
            syncWindowSystemBarAppearance(view = view, isDark = isDark)
            val focusListener = ViewTreeObserver.OnWindowFocusChangeListener { hasFocus ->
                if (hasFocus) {
                    syncWindowSystemBarAppearance(view = view, isDark = isDark)
                }
            }
            val observer = view.viewTreeObserver
            if (observer.isAlive) {
                observer.addOnWindowFocusChangeListener(focusListener)
            }
            onDispose {
                val disposeObserver = view.viewTreeObserver
                if (disposeObserver.isAlive) {
                    disposeObserver.removeOnWindowFocusChangeListener(focusListener)
                }
            }
        }
    }

    val materialColors = remember(colors) { colors.toMaterial3Scheme() }

    CompositionLocalProvider(
        LocalConfiguration provides themedConfiguration,
        LocalNnDeskColors provides colors,
        LocalNnDeskTypography provides typography,
        LocalNnDeskShapes provides shapes,
        LocalNnDeskSpacing provides spacing,
        LocalNnDeskMotion provides motion,
    ) {
        MaterialTheme(
            colorScheme = materialColors,
            content = content,
        )
    }
}

/**
 * 业务页面与组件访问单一设计令牌的静态只读门面。
 */
object NnDeskTheme {
    val colors: NnDeskColorScheme
        @Composable
        @ReadOnlyComposable
        get() = LocalNnDeskColors.current

    val typography: NnDeskTypography
        @Composable
        @ReadOnlyComposable
        get() = LocalNnDeskTypography.current

    val shapes: NnDeskShapes
        @Composable
        @ReadOnlyComposable
        get() = LocalNnDeskShapes.current

    val spacing: NnDeskSpacing
        @Composable
        @ReadOnlyComposable
        get() = LocalNnDeskSpacing.current

    /** [spacing] 的同义别名，兼容 `design-mobile.md` 中 `NnDeskTheme.metrics` 的调用方式。 */
    val metrics: NnDeskSpacing
        @Composable
        @ReadOnlyComposable
        get() = LocalNnDeskSpacing.current

    val motion: NnDeskMotion
        @Composable
        @ReadOnlyComposable
        get() = LocalNnDeskMotion.current

    val motionAllowed: Boolean
        @Composable
        @ReadOnlyComposable
        get() = false
}

/**
 * 解析三态主题偏好与系统深色模式为确定布尔值，供 UI 与单元测试共同断言。
 */
fun resolveIsDarkTheme(themeMode: NnDeskThemeMode, systemInDarkTheme: Boolean): Boolean =
    when (themeMode) {
        NnDeskThemeMode.LIGHT -> false
        NnDeskThemeMode.DARK -> true
        NnDeskThemeMode.SYSTEM -> systemInDarkTheme
    }

/**
 * 计算系统状态栏与导航栏是否应使用深色前景图标（浅色主题返回 `true` 即深色字，深色主题返回 `false` 即浅白字）。
 */
fun shouldUseLightSystemBarAppearance(isDarkTheme: Boolean): Boolean = !isDarkTheme

/**
 * 同步当前宿主 `Activity` 窗口及可选 `DialogWindowProvider` 子窗口的系统状态栏/导航栏图标明暗度。
 */
internal fun syncWindowSystemBarAppearance(view: View, isDark: Boolean) {
    val lightAppearance = shouldUseLightSystemBarAppearance(isDark)
    val dialogWindow = (view.parent as? DialogWindowProvider)?.window
    val activityWindow = view.context.findActivity()?.window

    if (dialogWindow != null) {
        applyLightBarAppearanceToWindow(window = dialogWindow, anchorView = view, lightBars = lightAppearance)
    }
    if (activityWindow != null && activityWindow !== dialogWindow) {
        applyLightBarAppearanceToWindow(
            window = activityWindow,
            anchorView = activityWindow.decorView,
            lightBars = lightAppearance,
        )
    }
}

private fun applyLightBarAppearanceToWindow(
    window: Window,
    anchorView: View,
    lightBars: Boolean,
) {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
        window.isNavigationBarContrastEnforced = false
    }
    val insetsController = WindowCompat.getInsetsController(window, anchorView)
    insetsController.isAppearanceLightStatusBars = lightBars
    insetsController.isAppearanceLightNavigationBars = lightBars
}

private tailrec fun Context.findActivity(): Activity? =
    when (this) {
        is Activity -> this
        is ContextWrapper -> baseContext?.findActivity()
        else -> null
    }

/**
 * 将 [NnDeskColorScheme] 单向投影为 Material3 [ColorScheme]，确保原生弹窗、输入框与菜单色调严丝合缝。
 */
private fun NnDeskColorScheme.toMaterial3Scheme(): ColorScheme =
    if (isDark) {
        darkColorScheme(
            primary = accent,
            onPrimary = primaryForeground,
            primaryContainer = selected,
            onPrimaryContainer = foreground,
            secondary = accent,
            onSecondary = primaryForeground,
            secondaryContainer = surfaceSubtle,
            onSecondaryContainer = foreground,
            background = background,
            onBackground = foreground,
            surface = surface,
            onSurface = foreground,
            surfaceVariant = surfaceSubtle,
            onSurfaceVariant = muted,
            outline = border,
            outlineVariant = borderStrong,
            error = danger,
            onError = primaryForeground,
            scrim = scrim,
        )
    } else {
        lightColorScheme(
            primary = accent,
            onPrimary = primaryForeground,
            primaryContainer = selected,
            onPrimaryContainer = foreground,
            secondary = accent,
            onSecondary = primaryForeground,
            secondaryContainer = surfaceSubtle,
            onSecondaryContainer = foreground,
            background = background,
            onBackground = foreground,
            surface = surface,
            onSurface = foreground,
            surfaceVariant = surfaceSubtle,
            onSurfaceVariant = muted,
            outline = border,
            outlineVariant = borderStrong,
            error = danger,
            onError = primaryForeground,
            scrim = scrim,
        )
    }
