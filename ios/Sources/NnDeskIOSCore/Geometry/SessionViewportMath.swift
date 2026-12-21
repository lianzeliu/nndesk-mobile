// @author kongweiguang

import Foundation

/// 平台无关的二维视口点坐标（单位：pt）。
public struct ViewportPoint: Equatable, Hashable, Sendable {
    public var x: Double
    public var y: Double

    public init(x: Double = 0, y: Double = 0) {
        self.x = x
        self.y = y
    }
}

/// 平台无关的二维视口宽高尺寸（单位：pt）。
public struct ViewportSize: Equatable, Hashable, Sendable {
    public var width: Double
    public var height: Double

    public init(width: Double = 0, height: Double = 0) {
        self.width = width
        self.height = height
    }

    public var isValid: Bool { width > 1.0 && height > 1.0 }
}

/// 平台无关的矩形区域（单位：pt）。
public struct ViewportRect: Equatable, Hashable, Sendable {
    public var x: Double
    public var y: Double
    public var width: Double
    public var height: Double

    public var midX: Double { x + width * 0.5 }
    public var midY: Double { y + height * 0.5 }
    public var maxX: Double { x + width }
    public var maxY: Double { y + height }

    public init(x: Double = 0, y: Double = 0, width: Double = 0, height: Double = 0) {
        self.x = x
        self.y = y
        self.width = width
        self.height = height
    }
}

/// 远端桌面归一化绝对坐标 `[0.0, 1.0]`。
public struct NormalizedPoint: Equatable, Hashable, Sendable {
    public var x: Float
    public var y: Float

    public init(x: Float = 0.5, y: Float = 0.5) {
        self.x = min(max(x, 0.0), 1.0)
        self.y = min(max(y, 0.0), 1.0)
    }
}

/// 远控会话视口几何完整状态：承载无级缩放、平移与键盘遮挡光标跟随避让偏移。
public struct SessionViewportState: Equatable, Sendable {
    public var containerSize: ViewportSize
    public var videoWidth: Int32
    public var videoHeight: Int32
    /// 当前缩放倍率，合法区间 `[1.0, 4.0]`。
    public var scale: Double
    /// 用户缩放/拖拽平移偏移（单位：pt，围绕容器中心）。
    public var panX: Double
    public var panY: Double
    /// 底部虚拟键盘或系统 IME + 快捷栏占据的遮挡高度（单位：pt）。
    public var bottomOccludedPts: Double
    /// 键盘弹起且光标位于下半屏时自动计算的向上避让推屏偏移（`<= 0` 表示向上推）。
    public var keyboardAvoidanceOffsetY: Double

    public init(
        containerSize: ViewportSize = ViewportSize(width: 844, height: 390),
        videoWidth: Int32 = 1920,
        videoHeight: Int32 = 1080,
        scale: Double = 1.0,
        panX: Double = 0.0,
        panY: Double = 0.0,
        bottomOccludedPts: Double = 0.0,
        keyboardAvoidanceOffsetY: Double = 0.0
    ) {
        self.containerSize = containerSize
        self.videoWidth = max(videoWidth, 1)
        self.videoHeight = max(videoHeight, 1)
        self.scale = min(max(scale, SessionViewportMath.minScale), SessionViewportMath.maxScale)
        self.panX = panX
        self.panY = panY
        self.bottomOccludedPts = max(bottomOccludedPts, 0.0)
        self.keyboardAvoidanceOffsetY = keyboardAvoidanceOffsetY
    }

    /// 扣除底部键盘遮挡后的上层独立裁切视口高度（供 `.clipped()` 容器绑定，根绝光标穿透到键盘上）。
    public var visibleClippedHeight: Double {
        max(containerSize.height - bottomOccludedPts, 1.0)
    }

    /// 合成用户平移与键盘推屏避让后的最终 Y 偏移。
    public var effectiveTranslateY: Double {
        panY + keyboardAvoidanceOffsetY
    }
}

/// 远控视口几何、坐标正反算、键盘避让推屏与自适应虚拟屏对齐纯函数集。
public enum SessionViewportMath {
    public static let minScale: Double = 1.0
    public static let maxScale: Double = 4.0
    /// 缩小至 `<= 1.02x` 时自动磁吸归位 `1.0x` 并清零平移，防止微幅残留黑边抖动。
    public static let snapToIdentityThreshold: Double = 1.02
    /// 键盘避让时光标距离可视裁切底缘的安全余量（pt）。
    public static let cursorKeyboardMarginPts: Double = 20.0

    /// 计算 `1.0x` 基准下按原始宽高比等比内接（Letterbox / Pillarbox）的视频矩形。
    /// 注意：基准矩形始终基于完整 `container` 计算，避免弹起键盘时将 16:9 桌面缩成邮票大小！
    public static func fittedVideoRect(
        container: ViewportSize,
        videoWidth: Int32,
        videoHeight: Int32
    ) -> ViewportRect {
        guard container.isValid else { return ViewportRect() }
        let vw = Double(max(videoWidth, 1))
        let vh = Double(max(videoHeight, 1))
        let fitScale = min(container.width / vw, container.height / vh)
        let drawW = vw * fitScale
        let drawH = vh * fitScale
        let originX = (container.width - drawW) * 0.5
        let originY = (container.height - drawH) * 0.5
        return ViewportRect(x: originX, y: originY, width: drawW, height: drawH)
    }

    /// 计算叠加 `scale`、`panX` 与 `effectiveTranslateY` 后的实际屏幕视频矩形。
    public static func transformedVideoRect(state: SessionViewportState) -> ViewportRect {
        let base = fittedVideoRect(
            container: state.containerSize,
            videoWidth: state.videoWidth,
            videoHeight: state.videoHeight
        )
        let centerX = state.containerSize.width * 0.5
        let centerY = state.containerSize.height * 0.5
        let scaledW = base.width * state.scale
        let scaledH = base.height * state.scale
        let x = centerX - scaledW * 0.5 + state.panX
        let y = centerY - scaledH * 0.5 + state.effectiveTranslateY
        return ViewportRect(x: x, y: y, width: scaledW, height: scaledH)
    }

    /// 以双指焦点 `focalPoint` 为锚点执行无级捏合缩放，夹紧 `[1.0, 4.0]` 并在 `<= 1.02x` 磁吸归位。
    public static func applyPinch(
        state: SessionViewportState,
        scaleDelta: Double,
        focalPoint: ViewportPoint
    ) -> SessionViewportState {
        guard scaleDelta.isFinite, scaleDelta > 0 else { return state }
        let rawScale = min(max(state.scale * scaleDelta, minScale), maxScale)
        var next = state
        if rawScale <= snapToIdentityThreshold {
            next.scale = 1.0
            next.panX = 0.0
            next.panY = 0.0
            return clampPanBounds(state: next)
        }

        let ratio = rawScale / state.scale
        let cx = state.containerSize.width * 0.5
        let cy = state.containerSize.height * 0.5
        let focusOffsetX = focalPoint.x - cx
        let focusOffsetY = focalPoint.y - cy

        next.scale = rawScale
        next.panX = focusOffsetX - (focusOffsetX - state.panX) * ratio
        next.panY = focusOffsetY - (focusOffsetY - state.panY) * ratio
        return clampPanBounds(state: next)
    }

    /// 在放大态（或 `1.0x` 底部被软键盘遮挡态）平移视口，并严格夹紧在远端画面有效边界内。
    ///
    /// 设计原因与约束：
    /// - 放大态（`scale > 1.0`）允许水平与垂直双向自由平移；
    /// - `1.0x` 未放大但底部存在键盘/扩展栏遮挡（`bottomOccludedPts > 1.0`）时，修复 `.viewOnly` 等模式下无法上滑查看被遮挡底部画面的缺陷，
    ///   仅放行垂直方向 `panY` 平移并保持 `panX = 0`。
    public static func applyPan(
        state: SessionViewportState,
        deltaX: Double,
        deltaY: Double
    ) -> SessionViewportState {
        var next = state
        if next.scale > 1.0 {
            next.panX += deltaX
            next.panY += deltaY
            return clampPanBounds(state: next)
        }
        if next.bottomOccludedPts > 1.0 {
            next.panX = 0
            next.panY += deltaY
            return clampPanBounds(state: next)
        }
        next.panX = 0
        next.panY = 0
        return next
    }

    /// 夹紧 `panX` / `panY`，确保画面边缘不会脱离可视容器形成多余黑空，同时允许键盘遮挡时将画面底缘上推至可视裁切底缘。
    public static func clampPanBounds(state: SessionViewportState) -> SessionViewportState {
        var next = state
        let base = fittedVideoRect(
            container: state.containerSize,
            videoWidth: state.videoWidth,
            videoHeight: state.videoHeight
        )
        let scaledW = base.width * next.scale
        let scaledH = base.height * next.scale
        let maxPanX = max((scaledW - state.containerSize.width) * 0.5, 0.0)
        let baseMaxPanY = max((scaledH - state.containerSize.height) * 0.5, 0.0)
        let unpannedBottom = state.containerSize.height * 0.5 + scaledH * 0.5
        let occlusionUpwardAllowance = next.bottomOccludedPts > 1.0
            ? min(next.visibleClippedHeight - unpannedBottom, 0.0)
            : 0.0
        let minPanY = min(-baseMaxPanY, occlusionUpwardAllowance)
        next.panX = min(max(next.panX, -maxPanX), maxPanX)
        next.panY = min(max(next.panY, minPanY), baseMaxPanY)
        return next
    }

    /// 根据底部键盘遮挡高度 `bottomOccludedPts` 与当前本地光标位置计算自动向上避让推屏偏移：
    /// - 键盘收起（`bottomOccludedPts <= 1`）时立即归零 `keyboardAvoidanceOffsetY = 0`；
    /// - 键盘弹起且光标在未避让状态下位于可视裁切底缘以下（含安全余量）时，平滑上推视频画面，
    ///   且最多上推至视频底缘贴齐可视裁切区底缘，绝不把画面推出黑空。
    public static func followCursorForKeyboardAvoidance(
        state: SessionViewportState,
        cursorNormalized: NormalizedPoint
    ) -> SessionViewportState {
        var next = state
        guard next.bottomOccludedPts > 1.0, next.containerSize.isValid else {
            next.keyboardAvoidanceOffsetY = 0.0
            return next
        }

        // 先计算不含避让偏移时的视频位置与光标 Y。
        var unshifted = next
        unshifted.keyboardAvoidanceOffsetY = 0.0
        let rect = transformedVideoRect(state: unshifted)
        let cursorScreenY = rect.y + Double(cursorNormalized.y) * rect.height
        let visibleBottom = next.visibleClippedHeight
        let targetSafeBottom = max(visibleBottom - cursorKeyboardMarginPts, visibleBottom * 0.5)

        if cursorScreenY <= targetSafeBottom {
            // 若当前已有上推偏移，检查保持上推后光标是否跑到了顶缘之外；若未超顶缘且用户正在下半屏打字，仅按需收敛。
            let currentCursorY = cursorScreenY + next.keyboardAvoidanceOffsetY
            if next.keyboardAvoidanceOffsetY < 0 && currentCursorY < cursorKeyboardMarginPts {
                let pullBack = cursorKeyboardMarginPts - currentCursorY
                next.keyboardAvoidanceOffsetY = min(0.0, next.keyboardAvoidanceOffsetY + pullBack)
            } else if cursorScreenY <= visibleBottom * 0.45 {
                next.keyboardAvoidanceOffsetY = 0.0
            }
            return next
        }

        let neededUpwardShift = targetSafeBottom - cursorScreenY // 负值
        // 最多允许把视频底缘上推到与 visibleBottom 对齐，避免底部露出多余黑边。
        let maxUpwardShift = min(visibleBottom - rect.maxY, 0.0)
        next.keyboardAvoidanceOffsetY = max(neededUpwardShift, maxUpwardShift)
        return next
    }

    /// 放大态（`scale > 1.0`）相对指针移动时的四边可视视口自动推屏 + 键盘避让复合跟随。
    ///
    /// 设计原因与约束：
    /// - 即使未开启软键盘（`bottomOccludedPts == 0`），当用户将画布放大后滑动触摸板指针逼近可视区域四边安全边距时，
    ///   以 `0.75` 阻尼平滑反推 `panX / panY`（并保底夹在硬边距内防止快速划动冲出视野），直到触达远端桌面物理边界；
    /// - 若同时开启了软键盘，可视底边自动取 `visibleClippedHeight` 并与 `followCursorForKeyboardAvoidance` 协同夹紧。
    public static func followCursorInVisibleViewport(
        state: SessionViewportState,
        cursorNormalized: NormalizedPoint
    ) -> SessionViewportState {
        var next = followCursorForKeyboardAvoidance(state: state, cursorNormalized: cursorNormalized)
        guard next.scale > 1.001, next.containerSize.isValid else {
            return next
        }

        let visibleW = next.containerSize.width
        let visibleH = next.visibleClippedHeight
        let rawMargin = min(max(min(visibleW, visibleH) * 0.14, 28.0), 60.0)
        let marginX = min(rawMargin, visibleW * 0.35)
        let marginY = min(rawMargin, visibleH * 0.35)
        let hardPadX = min(8.0, marginX)
        let hardPadY = min(8.0, marginY)

        let cursorPt = normalizedToViewPoint(state: next, norm: cursorNormalized)
        var pushX = 0.0
        var pushY = 0.0

        if cursorPt.x < marginX {
            pushX = max((marginX - cursorPt.x) * 0.75, hardPadX - cursorPt.x)
        } else if cursorPt.x > visibleW - marginX {
            pushX = min(((visibleW - marginX) - cursorPt.x) * 0.75, (visibleW - hardPadX) - cursorPt.x)
        }

        if cursorPt.y < marginY {
            pushY = max((marginY - cursorPt.y) * 0.75, hardPadY - cursorPt.y)
        } else if cursorPt.y > visibleH - marginY {
            pushY = min(((visibleH - marginY) - cursorPt.y) * 0.75, (visibleH - hardPadY) - cursorPt.y)
        }

        if abs(pushX) > 0.1 || abs(pushY) > 0.1 {
            next.panX += pushX
            next.panY += pushY
            next = clampPanBounds(state: next)
            if next.bottomOccludedPts > 1.0 {
                next = followCursorForKeyboardAvoidance(state: next, cursorNormalized: cursorNormalized)
            }
        }
        return next
    }

    /// 将屏幕触点坐标反算为远端桌面 `[0.0, 1.0]` 归一化绝对坐标；若点击在被键盘遮挡区域外则返回 `nil`。
    public static func viewPointToNormalized(
        state: SessionViewportState,
        point: ViewportPoint,
        clampToBounds: Bool = true
    ) -> NormalizedPoint? {
        guard state.containerSize.isValid else { return nil }
        if point.y > state.visibleClippedHeight {
            return nil
        }
        let rect = transformedVideoRect(state: state)
        guard rect.width > 0.5, rect.height > 0.5 else { return nil }

        let rawU = (point.x - rect.x) / rect.width
        let rawV = (point.y - rect.y) / rect.height
        if !clampToBounds && (rawU < 0.0 || rawU > 1.0 || rawV < 0.0 || rawV > 1.0) {
            return nil
        }
        return NormalizedPoint(
            x: Float(min(max(rawU, 0.0), 1.0)),
            y: Float(min(max(rawV, 0.0), 1.0))
        )
    }

    /// 将远端桌面 `[0.0, 1.0]` 归一化坐标映射回当前屏幕视口坐标（供 `0ms` 本地光标精确叠加绘制）。
    public static func normalizedToViewPoint(
        state: SessionViewportState,
        norm: NormalizedPoint
    ) -> ViewportPoint {
        let rect = transformedVideoRect(state: state)
        return ViewportPoint(
            x: rect.x + Double(norm.x) * rect.width,
            y: rect.y + Double(norm.y) * rect.height
        )
    }

    /// 计算匹配手机/平板当前方向与长宽比的远端自适应虚拟屏分辨率（8 像素对齐）。
    ///
    /// 设计原因与约束：
    /// - 必须尊重传入方向：竖屏（宽 < 高）返回竖屏分辨率，绝不能强制翻成横屏，
    ///   否则 Rust 核心 `compute_adaptive_mobile_virtual_resolution` 的竖屏保持逻辑永远收不到竖屏输入，
    ///   竖屏下建出的仍是横屏虚拟屏、画面上下大黑边（真机已复现）；
    /// - 长边等比钳制到 `1280...2560`（与 Rust 核心的长边上限一致），短边按原始长宽比等比缩放，
    ///   两边就近对齐 8 像素，确保 NVENC / VideoToolbox YUV420 宏块零绿边。
    public static func alignedAdaptiveResolution(
        screenWidthPx: Int32,
        screenHeightPx: Int32
    ) -> (width: Int32, height: Int32) {
        let portrait = screenWidthPx < screenHeightPx
        let rawLong = max(max(screenWidthPx, screenHeightPx), 1)
        let rawShort = max(min(screenWidthPx, screenHeightPx), 1)

        let targetLong = min(max(rawLong, 1280), 2560)
        let targetShort = Int32(
            (Double(targetLong) * Double(rawShort) / Double(rawLong)).rounded()
        )

        // 就近对齐 8 像素（与 Android `alignToMultipleOf8` 一致），避免向下取整放大比例误差。
        func align8(_ value: Int32) -> Int32 {
            max(((value + 4) / 8) * 8, 8)
        }
        let alignedLong = align8(targetLong)
        let alignedShort = align8(targetShort)
        return portrait
            ? (width: alignedShort, height: alignedLong)
            : (width: alignedLong, height: alignedShort)
    }

    /// 根据当前设备物理屏幕最高刷新率（如 ProMotion 120Hz 或普通 60Hz）返回真实可选帧率档位，绝不虚标。
    public static func supportedFpsTiers(maxScreenFps: Int32) -> [Int32] {
        let effectiveMax = max(maxScreenFps, 60)
        let candidates: [Int32] = [30, 60, 90, 120]
        return candidates.filter { $0 <= effectiveMax }
    }
}
