// @author kongweiguang

import Foundation

/// NNDesk iOS / iPadOS 度量、圆角、字号与动效预算令牌真值表（1:1 对齐 `design-mobile.md` §2.4）。
/// 全部数值采用平台无关的 `Double`（对应 iOS / iPadOS 的 `pt`），可在 Linux Swift 6 下直接单测校验。
public struct NnDeskMetricsTokens: Equatable, Sendable {
    /// 全局标准微交互过渡毫秒数（140ms 铁律）。
    public static let uiTransitionDurationMs: Int = 140
    /// 悬浮球闲置降透贴边等待毫秒数（3000ms）。
    public static let controlBallIdleDelayMs: Int = 3_000

    // MARK: - 圆角令牌（同心圆角原则）
    public let radiusSm: Double = 6.0
    public let radiusCtrl: Double = 8.0
    public let radiusPanel: Double = 10.0
    public let radiusCard: Double = 12.0
    public let radiusSheet: Double = 20.0
    public let radiusPill: Double = 999.0

    // MARK: - 间距与触控热区预算
    public let xxs: Double = 2.0
    public let xs: Double = 4.0
    public let sm: Double = 8.0
    public let md: Double = 12.0
    public let lg: Double = 16.0
    public let xl: Double = 20.0
    public let xxl: Double = 24.0
    public let hairline: Double = 1.0

    /// 移动端/触控界面最小可点击热区（48pt，兼容 Apple HIG 44pt 且对齐移动端 48dp 防误触标准）。
    public let minTouchTarget: Double = 48.0
    public let topBarHeight: Double = 56.0
    public let bottomBarHeight: Double = 64.0
    public let shortcutBarHeight: Double = 42.0
    public let shortcutKeyVisualHeight: Double = 34.0
    public let shortcutKeyMinWidth: Double = 44.0
    public let controlBallVisualSize: Double = 44.0
    public let controlBallIdleRetractOffset: Double = 10.0
    public let controlBallActiveOpacity: Double = 0.92
    public let controlBallIdleOpacity: Double = 0.42
    public let controlDrawerWidth: Double = 336.0
    public let toolDrawerWidth: Double = 380.0
    public let consoleMaxWidth: Double = 600.0
    public let pcKeyboardLandscapeHeightRatio: Double = 0.37

    // MARK: - 字号层级（pt）
    public let fontMicro: Double = 11.0
    public let fontXs: Double = 12.0
    public let fontSm: Double = 13.0
    public let fontBody: Double = 14.0
    public let fontHeading: Double = 16.0
    public let fontTitle: Double = 20.0
    public let monoXs: Double = 11.0
    public let monoSm: Double = 13.0
    public let monoBody: Double = 15.0

    public init() {}

    /// 根据系统 `accessibilityReduceMotion` 与应用内「减少动态效果」偏好计算动画秒数。
    /// 命中任一减动效开关时立即归零为 `0.0`，杜绝眩晕与过渡延迟。
    public func transitionSeconds(systemReduceMotion: Bool, appReduceMotion: Bool) -> Double {
        if systemReduceMotion || appReduceMotion {
            return 0.0
        }
        return Double(Self.uiTransitionDurationMs) / 1000.0
    }
}
