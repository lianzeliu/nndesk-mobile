// @author kongweiguang

import Foundation

/// 外观主题三态偏好，与桌面端 `ThemePreference` 及 Android `NnDeskThemeMode` 1:1 对齐。
public enum NnDeskThemeMode: String, CaseIterable, Codable, Sendable {
    case system
    case light
    case dark

    /// 返回面向中文设置页的可读文案。
    public var displayTitle: String {
        switch self {
        case .system: "跟随系统"
        case .light: "浅色"
        case .dark: "深色"
        }
    }
}

/// 远端桌面应用分类枚举，驱动设备详情页「快速启动」网格的 10 种主题化色彩与矢量图标。
public enum RemoteAppCategory: String, CaseIterable, Codable, Sendable {
    case browser
    case shell
    case codeIde
    case game
    case fileExplorer
    case officeDoc
    case mediaCreative
    case chatSocial
    case systemTool
    case genericApp
}

/// 零 UIKit / SwiftUI 依赖的纯数据 RGBA8888 颜色值对象。
/// 全 iOS 仓仅允许 `Theme/NnDeskPalette.swift` 将 `NnDeskRgba` 桥接为 `SwiftUI.Color` / `UIColor`。
public struct NnDeskRgba: Equatable, Hashable, Sendable {
    public let r: UInt8
    public let g: UInt8
    public let b: UInt8
    public let a: UInt8

    /// 使用 8-bit 通道构造颜色值（默认不透明 `a = 255`）。
    public init(r: UInt8, g: UInt8, b: UInt8, a: UInt8 = 255) {
        self.r = r
        self.g = g
        self.b = b
        self.a = a
    }

    /// 从 `0xAARRGGBB` 32 位无符号整型构造语义颜色，保证与 Android `Color(0xAARRGGBB)` 逐位一致。
    public init(argb: UInt32) {
        self.a = UInt8((argb >> 24) & 0xFF)
        self.r = UInt8((argb >> 16) & 0xFF)
        self.g = UInt8((argb >> 8) & 0xFF)
        self.b = UInt8(argb & 0xFF)
    }

    /// 从 `0xRRGGBB` 24 位无符号整型与 `[0.0, 1.0]` 不透明度构造语义颜色。
    public init(rgb: UInt32, alpha: Double = 1.0) {
        let clampedAlpha = min(max(alpha, 0.0), 1.0)
        self.r = UInt8((rgb >> 16) & 0xFF)
        self.g = UInt8((rgb >> 8) & 0xFF)
        self.b = UInt8(rgb & 0xFF)
        self.a = UInt8((clampedAlpha * 255.0).rounded())
    }

    /// 归一化红色分量 `[0.0, 1.0]`。
    public var redUnit: Double { Double(r) / 255.0 }
    /// 归一化绿色分量 `[0.0, 1.0]`。
    public var greenUnit: Double { Double(g) / 255.0 }
    /// 归一化蓝色分量 `[0.0, 1.0]`。
    public var blueUnit: Double { Double(b) / 255.0 }
    /// 归一化透明度分量 `[0.0, 1.0]`。
    public var opacityUnit: Double { Double(a) / 255.0 }

    /// 派生新的不透明度副本，用于同源计算弱底色或描边透明度。
    public func withOpacity(_ alpha: Double) -> NnDeskRgba {
        let clamped = min(max(alpha, 0.0), 1.0)
        return NnDeskRgba(r: r, g: g, b: b, a: UInt8((clamped * 255.0).rounded()))
    }
}

/// NNDesk iOS / iPadOS 唯一语义颜色真值表（1:1 完整对齐桌面端 `palette.rs` 与 Android `NnDeskPalette.kt`）。
public struct NnDeskColorTokens: Equatable, Sendable {
    public let isDark: Bool
    public let background: NnDeskRgba
    public let sidebar: NnDeskRgba
    public let surface: NnDeskRgba
    public let surfaceSubtle: NnDeskRgba
    public let hover: NnDeskRgba
    public let selected: NnDeskRgba
    public let foreground: NnDeskRgba
    public let muted: NnDeskRgba
    public let subtle: NnDeskRgba
    public let border: NnDeskRgba
    public let borderStrong: NnDeskRgba
    public let accent: NnDeskRgba
    public let accentHover: NnDeskRgba
    public let accentSoft: NnDeskRgba
    public let primaryForeground: NnDeskRgba
    public let darkForeground: NnDeskRgba
    public let success: NnDeskRgba
    public let successDot: NnDeskRgba
    public let successPillBg: NnDeskRgba
    public let successPillBorder: NnDeskRgba
    public let warning: NnDeskRgba
    public let warningSoft: NnDeskRgba
    public let danger: NnDeskRgba
    public let dangerSoft: NnDeskRgba
    public let popupSurface: NnDeskRgba
    public let popupBorder: NnDeskRgba
    public let scrim: NnDeskRgba
    public let videoCanvasBackdrop: NnDeskRgba
    public let hudSurface: NnDeskRgba
    public let hudBorder: NnDeskRgba
    public let hudForeground: NnDeskRgba
    public let hudAccent: NnDeskRgba
    public let controlBallSurface: NnDeskRgba
    public let controlBallBorder: NnDeskRgba
    public let controlBallForeground: NnDeskRgba
    public let cursorFill: NnDeskRgba
    public let cursorStroke: NnDeskRgba
    public let osWindows: NnDeskRgba
    public let osMacos: NnDeskRgba
    public let osLinux: NnDeskRgba
    public let osOffline: NnDeskRgba
    public let appTileBrowser: NnDeskRgba
    public let appTileShell: NnDeskRgba
    public let appTileCode: NnDeskRgba
    public let appTileGame: NnDeskRgba
    public let appTileExplorer: NnDeskRgba
    public let appTileOffice: NnDeskRgba
    public let appTileMedia: NnDeskRgba
    public let appTileChat: NnDeskRgba
    public let appTileSystem: NnDeskRgba

    /// 主色按钮按压态别名，对齐 `design-mobile.md` §2.2。
    public var accentPressed: NnDeskRgba { accentHover }

    /// 按设备在线状态返回状态胶囊背景色与前景色对，避免业务视图散落分支。
    public func statusPillColors(online: Bool) -> (background: NnDeskRgba, foreground: NnDeskRgba) {
        online ? (successPillBg, success) : (hover, subtle)
    }

    /// 按远端应用分类返回「快速启动」圆角磁贴底色与前景图标色。
    public func remoteAppIconColors(category: RemoteAppCategory) -> (background: NnDeskRgba, foreground: NnDeskRgba) {
        switch category {
        case .browser: (appTileBrowser, primaryForeground)
        case .shell: (appTileShell, hudAccent)
        case .codeIde: (appTileCode, primaryForeground)
        case .game: (appTileGame, primaryForeground)
        case .fileExplorer: (appTileExplorer, primaryForeground)
        case .officeDoc: (appTileOffice, primaryForeground)
        case .mediaCreative: (appTileMedia, primaryForeground)
        case .chatSocial: (appTileChat, primaryForeground)
        case .systemTool: (appTileSystem, primaryForeground)
        case .genericApp: (accent, primaryForeground)
        }
    }

    /// 根据最终深浅布尔标志解析完整语义色板。
    public static func resolve(isDark: Bool) -> NnDeskColorTokens {
        isDark ? dark() : light()
    }

    /// 构造浅色模式语义色板（严格 1:1 对齐 `NnDeskPalette.light()`）。
    public static func light() -> NnDeskColorTokens {
        let accent = NnDeskRgba(argb: 0xFF2563EB)
        let warning = NnDeskRgba(argb: 0xFFD97706)
        let danger = NnDeskRgba(argb: 0xFFDC2626)
        let white = NnDeskRgba(argb: 0xFFFFFFFF)
        let slate900 = NnDeskRgba(argb: 0xFF0F172A)

        return NnDeskColorTokens(
            isDark: false,
            background: white,
            sidebar: NnDeskRgba(argb: 0xFFF5F6F8),
            surface: white,
            surfaceSubtle: NnDeskRgba(argb: 0xFFF7F8FA),
            hover: NnDeskRgba(argb: 0xFFECEFF4),
            selected: NnDeskRgba(argb: 0xFFE6EBF4),
            foreground: NnDeskRgba(argb: 0xFF14181F),
            muted: NnDeskRgba(argb: 0xFF5C6675),
            subtle: NnDeskRgba(argb: 0xFF8A94A6),
            border: NnDeskRgba(argb: 0xFFE5E8EE),
            borderStrong: NnDeskRgba(argb: 0xFFD5DBE5),
            accent: accent,
            accentHover: NnDeskRgba(argb: 0xFF1D4ED8),
            accentSoft: accent.withOpacity(0.10),
            primaryForeground: white,
            darkForeground: NnDeskRgba(argb: 0xFF0B0E14),
            success: NnDeskRgba(argb: 0xFF167348),
            successDot: NnDeskRgba(argb: 0xFF22C55E),
            successPillBg: NnDeskRgba(argb: 0x1F167348),
            successPillBorder: NnDeskRgba(argb: 0x39167348),
            warning: warning,
            warningSoft: warning.withOpacity(0.12),
            danger: danger,
            dangerSoft: danger.withOpacity(0.08),
            popupSurface: white.withOpacity(0.96),
            popupBorder: NnDeskRgba(argb: 0xFFD5DBE5),
            scrim: slate900.withOpacity(0.28),
            videoCanvasBackdrop: NnDeskRgba(argb: 0xFF000000),
            hudSurface: NnDeskRgba(argb: 0xC70A0C10),
            hudBorder: white.withOpacity(0.14),
            hudForeground: NnDeskRgba(argb: 0xFFF8FAFC),
            hudAccent: NnDeskRgba(argb: 0xFF4ADE80),
            controlBallSurface: NnDeskRgba(argb: 0xC70A0C10),
            controlBallBorder: white.withOpacity(0.22),
            controlBallForeground: NnDeskRgba(argb: 0xFFF8FAFC),
            cursorFill: white,
            cursorStroke: slate900,
            osWindows: NnDeskRgba(argb: 0xFF1D74F5),
            osMacos: NnDeskRgba(argb: 0xFF27272A),
            osLinux: NnDeskRgba(argb: 0xFFEA580C),
            osOffline: NnDeskRgba(argb: 0xFF9CA3AF),
            appTileBrowser: NnDeskRgba(argb: 0xFF0284C7),
            appTileShell: NnDeskRgba(argb: 0xFF1E293B),
            appTileCode: NnDeskRgba(argb: 0xFF4F46E5),
            appTileGame: NnDeskRgba(argb: 0xFFE11D48),
            appTileExplorer: NnDeskRgba(argb: 0xFFD97706),
            appTileOffice: NnDeskRgba(argb: 0xFF2563EB),
            appTileMedia: NnDeskRgba(argb: 0xFF7C3AED),
            appTileChat: NnDeskRgba(argb: 0xFF059669),
            appTileSystem: NnDeskRgba(argb: 0xFF0D9488)
        )
    }

    /// 构造深色模式语义色板（严格 1:1 对齐 `NnDeskPalette.dark()`）。
    public static func dark() -> NnDeskColorTokens {
        let accent = NnDeskRgba(argb: 0xFF3B82F6)
        let warning = NnDeskRgba(argb: 0xFFF59E0B)
        let danger = NnDeskRgba(argb: 0xFFF87171)
        let white = NnDeskRgba(argb: 0xFFFFFFFF)
        let black = NnDeskRgba(argb: 0xFF000000)
        let slate900 = NnDeskRgba(argb: 0xFF0F172A)

        return NnDeskColorTokens(
            isDark: true,
            background: NnDeskRgba(argb: 0xFF161920),
            sidebar: NnDeskRgba(argb: 0xFF12151B),
            surface: NnDeskRgba(argb: 0xFF1C2029),
            surfaceSubtle: NnDeskRgba(argb: 0xFF181B23),
            hover: NnDeskRgba(argb: 0xFF252A36),
            selected: NnDeskRgba(argb: 0xFF232D40),
            foreground: NnDeskRgba(argb: 0xFFEDF1F7),
            muted: NnDeskRgba(argb: 0xFF9AA4B5),
            subtle: NnDeskRgba(argb: 0xFF6C7588),
            border: NnDeskRgba(argb: 0xFF262B36),
            borderStrong: NnDeskRgba(argb: 0xFF343B4A),
            accent: accent,
            accentHover: NnDeskRgba(argb: 0xFF60A5FA),
            accentSoft: accent.withOpacity(0.16),
            primaryForeground: white,
            darkForeground: NnDeskRgba(argb: 0xFF0B0E14),
            success: NnDeskRgba(argb: 0xFF22C55E),
            successDot: NnDeskRgba(argb: 0xFF22C55E),
            successPillBg: NnDeskRgba(argb: 0x2922C55E),
            successPillBorder: NnDeskRgba(argb: 0x4722C55E),
            warning: warning,
            warningSoft: warning.withOpacity(0.16),
            danger: danger,
            dangerSoft: danger.withOpacity(0.12),
            popupSurface: NnDeskRgba(argb: 0xFF1A1E27).withOpacity(0.96),
            popupBorder: NnDeskRgba(argb: 0xFF343B4A),
            scrim: black.withOpacity(0.48),
            videoCanvasBackdrop: black,
            hudSurface: NnDeskRgba(argb: 0xC70A0C10),
            hudBorder: white.withOpacity(0.14),
            hudForeground: NnDeskRgba(argb: 0xFFF8FAFC),
            hudAccent: NnDeskRgba(argb: 0xFF4ADE80),
            controlBallSurface: NnDeskRgba(argb: 0xC70A0C10),
            controlBallBorder: white.withOpacity(0.22),
            controlBallForeground: NnDeskRgba(argb: 0xFFF8FAFC),
            cursorFill: white,
            cursorStroke: slate900,
            osWindows: NnDeskRgba(argb: 0xFF1D74F5),
            osMacos: NnDeskRgba(argb: 0xFF3F3F46),
            osLinux: NnDeskRgba(argb: 0xFFEA580C),
            osOffline: NnDeskRgba(argb: 0xFF6B7280),
            appTileBrowser: NnDeskRgba(argb: 0xFF0369A1),
            appTileShell: NnDeskRgba(argb: 0xFF0F172A),
            appTileCode: NnDeskRgba(argb: 0xFF4338CA),
            appTileGame: NnDeskRgba(argb: 0xFFBE123C),
            appTileExplorer: NnDeskRgba(argb: 0xFFB45309),
            appTileOffice: NnDeskRgba(argb: 0xFF1D4ED8),
            appTileMedia: NnDeskRgba(argb: 0xFF6D28D9),
            appTileChat: NnDeskRgba(argb: 0xFF047857),
            appTileSystem: NnDeskRgba(argb: 0xFF0F766E)
        )
    }
}
