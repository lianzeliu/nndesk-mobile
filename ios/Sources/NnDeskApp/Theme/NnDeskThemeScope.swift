// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import NnDeskIOSCore
import SwiftUI
import UIKit

/// 动效上下文：动画已关闭，全部瞬时切换。
public struct NnDeskMotionContext: Equatable, Sendable {
    public let transitionDurationSeconds: Double = 0

    public var motionAllowed: Bool { false }

    public var transitionAnimation: Animation? { nil }

    public init() {}
}

/// 聚合主题上下文：统一承载语义色板、度量令牌、明暗状态与动效预算。
public struct NnDeskThemeContext: Equatable, Sendable {
    public let themeMode: NnDeskThemeMode
    public let isDark: Bool
    public let palette: NnDeskPalette
    public let metrics: NnDeskMetricsTokens
    public let motion: NnDeskMotionContext

    /// 与 Android `NnDeskTheme.colors` 保持同名习惯。
    public var colors: NnDeskPalette { palette }
    public var motionAllowed: Bool { motion.motionAllowed }
    public var transitionAnimation: Animation? { motion.transitionAnimation }

    public init(
        themeMode: NnDeskThemeMode = .system,
        isDark: Bool = false,
        palette: NnDeskPalette = .light(),
        metrics: NnDeskMetricsTokens = NnDeskMetricsTokens(),
        motion: NnDeskMotionContext = NnDeskMotionContext()
    ) {
        self.themeMode = themeMode
        self.isDark = isDark
        self.palette = palette
        self.metrics = metrics
        self.motion = motion
    }
}

// MARK: - SwiftUI Environment Keys

private struct NnDeskThemeEnvironmentKey: EnvironmentKey {
    static let defaultValue = NnDeskThemeContext()
}

private struct NnDeskColorsEnvironmentKey: EnvironmentKey {
    static let defaultValue = NnDeskPalette.light()
}

private struct NnDeskMetricsEnvironmentKey: EnvironmentKey {
    static let defaultValue = NnDeskMetricsTokens()
}

private struct NnDeskMotionEnvironmentKey: EnvironmentKey {
    static let defaultValue = NnDeskMotionContext()
}

public extension EnvironmentValues {
    var nnDeskTheme: NnDeskThemeContext {
        get { self[NnDeskThemeEnvironmentKey.self] }
        set { self[NnDeskThemeEnvironmentKey.self] = newValue }
    }

    var nnDeskColors: NnDeskPalette {
        get { self[NnDeskColorsEnvironmentKey.self] }
        set { self[NnDeskColorsEnvironmentKey.self] = newValue }
    }

    var nnDeskPalette: NnDeskPalette {
        get { self[NnDeskColorsEnvironmentKey.self] }
        set { self[NnDeskColorsEnvironmentKey.self] = newValue }
    }

    var nnDeskMetrics: NnDeskMetricsTokens {
        get { self[NnDeskMetricsEnvironmentKey.self] }
        set { self[NnDeskMetricsEnvironmentKey.self] = newValue }
    }

    var nnDeskMotion: NnDeskMotionContext {
        get { self[NnDeskMotionEnvironmentKey.self] }
        set { self[NnDeskMotionEnvironmentKey.self] = newValue }
    }
}

/// 顶层主题作用域：解析三态主题偏好，向子树注入设计令牌，并在 `UIWindowScene.windows` 层同步外观模式。
///
/// 设计原因与根因化解：
/// - 仅在普通视图上挂 `.preferredColorScheme` 在 `.system` 切回或弹出独立 UIKit 控制器（如 `UIDocumentPicker`、
///   `SFSafariViewController`、多层 `.sheet`）时可能出现状态栏图标或背景串色隐身；
/// - 因此在主线程同步更新所有连接 `UIWindowScene.windows` 的 `overrideUserInterfaceStyle`（`.unspecified` /
///   `.light` / `.dark`），并从窗口根 `traitCollection` 读取未覆写的系统底色模式以支持 `.system` 实时跟随。
@MainActor
public struct NnDeskThemeScope<Content: View>: View {
    @Environment(\.colorScheme) private var environmentColorScheme

    private let themeMode: NnDeskThemeMode
    private let content: () -> Content

    public init(
        themeMode: NnDeskThemeMode,
        @ViewBuilder content: @escaping () -> Content
    ) {
        self.themeMode = themeMode
        self.content = content
    }

    private var resolvedIsDark: Bool {
        switch themeMode {
        case .light:
            return false
        case .dark:
            return true
        case .system:
            return querySystemDarkStyleFallback(environmentScheme: environmentColorScheme)
        }
    }

    private var preferredSchemeOverride: ColorScheme? {
        switch themeMode {
        case .system: nil
        case .light: .light
        case .dark: .dark
        }
    }

    public var body: some View {
        let isDark = resolvedIsDark
        let metrics = NnDeskMetricsTokens()
        let palette = NnDeskPalette.resolve(isDark: isDark)
        let motion = NnDeskMotionContext()
        let themeContext = NnDeskThemeContext(
            themeMode: themeMode,
            isDark: isDark,
            palette: palette,
            metrics: metrics,
            motion: motion
        )

        content()
            .environment(\.nnDeskTheme, themeContext)
            .environment(\.nnDeskColors, palette)
            .environment(\.nnDeskMetrics, metrics)
            .environment(\.nnDeskMotion, motion)
            .preferredColorScheme(preferredSchemeOverride)
            .tint(palette.accent)
            .onAppear {
                applyWindowUserInterfaceStyle(for: themeMode)
            }
            .onChange(of: themeMode) { _, newMode in
                applyWindowUserInterfaceStyle(for: newMode)
            }
    }

    /// 读取前景活跃 `UIWindowScene` 自身未受窗口 `overrideUserInterfaceStyle` 污染的 `traitCollection`，
    /// 摒弃 iOS 17 已废弃的屏幕级特征集合读取方式。
    @MainActor
    private func querySystemDarkStyleFallback(environmentScheme: ColorScheme) -> Bool {
        if let activeScene = UIApplication.shared.connectedScenes
            .compactMap({ $0 as? UIWindowScene })
            .first(where: { $0.activationState == .foregroundActive || $0.activationState == .foregroundInactive })
        {
            let sceneStyle = activeScene.traitCollection.userInterfaceStyle
            if sceneStyle == .dark { return true }
            if sceneStyle == .light { return false }
        }
        return environmentScheme == .dark
    }

    /// 同步活跃 `UIWindowScene` 下全部窗口的 `overrideUserInterfaceStyle`，确保弹窗、Sheet 与状态栏明暗一致。
    @MainActor
    private func applyWindowUserInterfaceStyle(for mode: NnDeskThemeMode) {
        let targetStyle: UIUserInterfaceStyle = switch mode {
        case .system: .unspecified
        case .light: .light
        case .dark: .dark
        }

        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        for scene in scenes {
            for window in scene.windows where window.overrideUserInterfaceStyle != targetStyle {
                window.overrideUserInterfaceStyle = targetStyle
            }
        }
    }
}
#endif
