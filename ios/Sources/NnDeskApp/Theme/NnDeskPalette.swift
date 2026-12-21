// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import CoreGraphics
import Foundation
import NnDeskIOSCore
import SwiftUI
import UIKit

/// 全 iOS 仓唯一允许从 `NnDeskRgba` 构造 `SwiftUI.Color` 与 `UIColor` 的语义色板。
///
/// 设计原因与约束：
/// - 严守门禁红线：其他任何 `.swift` 视图或组件文件严禁出现 `Color(red:...)`、`UIColor(...)` 或 `#colorLiteral`；
/// - 完整映射 `NnDeskColorTokens` 的全部 60+ 语义属性，并额外提供 `2B` 矢量品牌徽标渐变色、
///   透明色常量与远端 RGBA32 自定义光标 `CGImage` 转换器。
public struct NnDeskPalette: Equatable, Sendable {
    public let tokens: NnDeskColorTokens
    public let isDark: Bool

    // MARK: - 基础表面与前景文字
    public let background: Color
    public let sidebar: Color
    public let surface: Color
    public let surfaceSubtle: Color
    public let hover: Color
    public let selected: Color
    public let foreground: Color
    public let muted: Color
    public let subtle: Color
    public let border: Color
    public let borderStrong: Color

    // MARK: - 品牌强调色与功能状态色
    public let accent: Color
    public let accentHover: Color
    public let accentPressed: Color
    public let accentSoft: Color
    public let primaryForeground: Color
    public let darkForeground: Color
    public let success: Color
    public let successDot: Color
    public let successPillBg: Color
    public let successPillBorder: Color
    public let warning: Color
    public let warningSoft: Color
    public let danger: Color
    public let dangerSoft: Color

    // MARK: - 弹窗与遮罩
    public let popupSurface: Color
    public let popupBorder: Color
    public let scrim: Color

    // MARK: - 设备详情 Hero 流光画布

    // MARK: - 远控会话视口、HUD 与本地光标
    public let videoCanvasBackdrop: Color
    public let hudSurface: Color
    public let hudBorder: Color
    public let hudForeground: Color
    public let hudAccent: Color
    public let controlBallSurface: Color
    public let controlBallBorder: Color
    public let controlBallForeground: Color
    public let cursorFill: Color
    public let cursorStroke: Color

    // MARK: - 操作系统与应用分类磁贴
    public let osWindows: Color
    public let osMacos: Color
    public let osLinux: Color
    public let osOffline: Color
    public let appTileBrowser: Color
    public let appTileShell: Color
    public let appTileCode: Color
    public let appTileGame: Color
    public let appTileExplorer: Color
    public let appTileOffice: Color
    public let appTileMedia: Color
    public let appTileChat: Color
    public let appTileSystem: Color

    // MARK: - 2B 陶瓷白·苹果蓝品牌矢量徽标专用色（对齐 nndesk-logo.svg）
    public let logoBgTop: Color
    public let logoBgBottom: Color
    public let logoStroke: Color
    public let logoBarStart: Color
    public let logoBarEnd: Color
    public let logoMainStart: Color
    public let logoMainEnd: Color
    public let logoDotStart: Color
    public let logoDotEnd: Color
    public let logoShadow: Color

    // MARK: - 共享透明与 UIKit 桥接常量
    public static let clear: Color = .clear
    public static var uiClear: UIColor { .clear }

    /// 供 `SampleBufferVideoView` 等 UIKit 宿主视图直接设置纯黑视频衬底，避免裸 `UIColor` 调用。
    public var uiVideoCanvasBackdrop: UIColor {
        Self.uiColor(tokens.videoCanvasBackdrop)
    }

    public init(tokens: NnDeskColorTokens) {
        self.tokens = tokens
        self.isDark = tokens.isDark

        self.background = Self.color(tokens.background)
        self.sidebar = Self.color(tokens.sidebar)
        self.surface = Self.color(tokens.surface)
        self.surfaceSubtle = Self.color(tokens.surfaceSubtle)
        self.hover = Self.color(tokens.hover)
        self.selected = Self.color(tokens.selected)
        self.foreground = Self.color(tokens.foreground)
        self.muted = Self.color(tokens.muted)
        self.subtle = Self.color(tokens.subtle)
        self.border = Self.color(tokens.border)
        self.borderStrong = Self.color(tokens.borderStrong)

        self.accent = Self.color(tokens.accent)
        self.accentHover = Self.color(tokens.accentHover)
        self.accentPressed = Self.color(tokens.accentPressed)
        self.accentSoft = Self.color(tokens.accentSoft)
        self.primaryForeground = Self.color(tokens.primaryForeground)
        self.darkForeground = Self.color(tokens.darkForeground)
        self.success = Self.color(tokens.success)
        self.successDot = Self.color(tokens.successDot)
        self.successPillBg = Self.color(tokens.successPillBg)
        self.successPillBorder = Self.color(tokens.successPillBorder)
        self.warning = Self.color(tokens.warning)
        self.warningSoft = Self.color(tokens.warningSoft)
        self.danger = Self.color(tokens.danger)
        self.dangerSoft = Self.color(tokens.dangerSoft)

        self.popupSurface = Self.color(tokens.popupSurface)
        self.popupBorder = Self.color(tokens.popupBorder)
        self.scrim = Self.color(tokens.scrim)


        self.videoCanvasBackdrop = Self.color(tokens.videoCanvasBackdrop)
        self.hudSurface = Self.color(tokens.hudSurface)
        self.hudBorder = Self.color(tokens.hudBorder)
        self.hudForeground = Self.color(tokens.hudForeground)
        self.hudAccent = Self.color(tokens.hudAccent)
        self.controlBallSurface = Self.color(tokens.controlBallSurface)
        self.controlBallBorder = Self.color(tokens.controlBallBorder)
        self.controlBallForeground = Self.color(tokens.controlBallForeground)
        self.cursorFill = Self.color(tokens.cursorFill)
        self.cursorStroke = Self.color(tokens.cursorStroke)

        self.osWindows = Self.color(tokens.osWindows)
        self.osMacos = Self.color(tokens.osMacos)
        self.osLinux = Self.color(tokens.osLinux)
        self.osOffline = Self.color(tokens.osOffline)
        self.appTileBrowser = Self.color(tokens.appTileBrowser)
        self.appTileShell = Self.color(tokens.appTileShell)
        self.appTileCode = Self.color(tokens.appTileCode)
        self.appTileGame = Self.color(tokens.appTileGame)
        self.appTileExplorer = Self.color(tokens.appTileExplorer)
        self.appTileOffice = Self.color(tokens.appTileOffice)
        self.appTileMedia = Self.color(tokens.appTileMedia)
        self.appTileChat = Self.color(tokens.appTileChat)
        self.appTileSystem = Self.color(tokens.appTileSystem)

        self.logoBgTop = Self.color(NnDeskRgba(rgb: 0xFFFFFF))
        self.logoBgBottom = Self.color(NnDeskRgba(rgb: 0xEEF2F8))
        self.logoStroke = Self.color(NnDeskRgba(rgb: 0x0F172A, alpha: 0.08))
        self.logoBarStart = Self.color(NnDeskRgba(rgb: 0x60B8FF))
        self.logoBarEnd = Self.color(NnDeskRgba(rgb: 0x93D2FF))
        self.logoMainStart = Self.color(NnDeskRgba(rgb: 0x1E8BFF))
        self.logoMainEnd = Self.color(NnDeskRgba(rgb: 0x0056E0))
        self.logoDotStart = Self.color(NnDeskRgba(rgb: 0x38BDF8))
        self.logoDotEnd = Self.color(NnDeskRgba(rgb: 0x007AFF))
        self.logoShadow = Self.color(NnDeskRgba(rgb: 0x0052CC, alpha: 0.18))

    }

    public static func light() -> NnDeskPalette {
        NnDeskPalette(tokens: .light())
    }

    public static func dark() -> NnDeskPalette {
        NnDeskPalette(tokens: .dark())
    }

    public static func resolve(isDark: Bool) -> NnDeskPalette {
        NnDeskPalette(tokens: .resolve(isDark: isDark))
    }

    // MARK: - 唯一底层颜色转换出口

    /// 将纯数据 `NnDeskRgba` 转换为 `SwiftUI.Color`（无标签重载）。
    public static func color(_ rgba: NnDeskRgba) -> Color {
        Color(
            .sRGB,
            red: rgba.redUnit,
            green: rgba.greenUnit,
            blue: rgba.blueUnit,
            opacity: rgba.opacityUnit
        )
    }

    /// 将纯数据 `NnDeskRgba` 转换为 `SwiftUI.Color`（带标签重载）。
    public static func color(from rgba: NnDeskRgba) -> Color {
        color(rgba)
    }

    /// 将纯数据 `NnDeskRgba` 转换为 `UIKit.UIColor`（无标签重载）。
    public static func uiColor(_ rgba: NnDeskRgba) -> UIColor {
        UIColor(
            red: CGFloat(rgba.redUnit),
            green: CGFloat(rgba.greenUnit),
            blue: CGFloat(rgba.blueUnit),
            alpha: CGFloat(rgba.opacityUnit)
        )
    }

    /// 将纯数据 `NnDeskRgba` 转换为 `UIKit.UIColor`（带标签重载）。
    public static func uiColor(from rgba: NnDeskRgba) -> UIColor {
        uiColor(rgba)
    }

    // MARK: - 业务语义色彩查询

    public func statusPillColors(online: Bool) -> (background: Color, foreground: Color) {
        let pair = tokens.statusPillColors(online: online)
        return (Self.color(pair.background), Self.color(pair.foreground))
    }

    public func remoteAppIconColors(category: RemoteAppCategory) -> (background: Color, foreground: Color) {
        let pair = tokens.remoteAppIconColors(category: category)
        return (Self.color(pair.background), Self.color(pair.foreground))
    }

    /// 将协议层 `CursorSnapshot` 的 RGBA32 原始像素安全转换为 `CGImage`，供本地 0ms 光标层绘制。
    public static func cgImageFromRgbaBytes(_ data: Data, width: Int, height: Int) -> CGImage? {
        guard width > 0, height > 0, width <= 512, height <= 512 else { return nil }
        let bytesPerRow = width * 4
        let expectedBytes = bytesPerRow * height
        guard data.count >= expectedBytes else { return nil }

        let colorSpace = CGColorSpaceCreateDeviceRGB()
        let bitmapInfo = CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue)
            .union(.byteOrder32Big)
        guard let provider = CGDataProvider(data: data.prefix(expectedBytes) as CFData) else {
            return nil
        }
        return CGImage(
            width: width,
            height: height,
            bitsPerComponent: 8,
            bitsPerPixel: 32,
            bytesPerRow: bytesPerRow,
            space: colorSpace,
            bitmapInfo: bitmapInfo,
            provider: provider,
            decode: nil,
            shouldInterpolate: false,
            intent: .defaultIntent
        )
    }
}
#endif
