// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import SwiftUI

/// `nnDesk` 品牌 `NN` 矢量徽标画布（与桌面版图标一致）。
///
/// 设计原因与约束：
/// - 按桌面端 `resources/icons/nndesk-256.png` 量测几何复刻（128 坐标系）：
///   陶瓷白超椭圆底 + 8% 透明度细内描边 + 蓝到青渐变双 `N` 圆头描边；
/// - 严守零裸色值红线，全部渐变端点、描边与投影色均从 `@Environment(\.nnDeskColors)` 读取。
@MainActor
public struct NnDesk2BLogoCanvas: View {
    @Environment(\.nnDeskColors) private var colors

    private let size: CGFloat
    private let showBackground: Bool

    public init(size: CGFloat = 24, showBackground: Bool = true) {
        self.size = size
        self.showBackground = showBackground
    }

    public var body: some View {
        Canvas { context, canvasSize in
            let side = min(canvasSize.width, canvasSize.height)
            guard side > 0 else { return }
            let scale = side / 128.0
            let offsetX = (canvasSize.width - side) * 0.5
            let offsetY = (canvasSize.height - side) * 0.5

            func pt(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
                CGPoint(x: offsetX + x * scale, y: offsetY + y * scale)
            }

            if showBackground {
                var bgPath = Path()
                bgPath.move(to: pt(64, 6))
                bgPath.addCurve(to: pt(122, 64), control1: pt(101, 6), control2: pt(122, 27))
                bgPath.addCurve(to: pt(64, 122), control1: pt(122, 101), control2: pt(101, 122))
                bgPath.addCurve(to: pt(6, 64), control1: pt(27, 122), control2: pt(6, 101))
                bgPath.addCurve(to: pt(64, 6), control1: pt(6, 27), control2: pt(27, 6))
                bgPath.closeSubpath()

                context.fill(
                    bgPath,
                    with: .linearGradient(
                        Gradient(colors: [colors.logoBgTop, colors.logoBgBottom]),
                        startPoint: pt(64, 6),
                        endPoint: pt(64, 122)
                    )
                )

                var borderPath = Path()
                borderPath.move(to: pt(64, 7))
                borderPath.addCurve(to: pt(121, 64), control1: pt(100.3, 7), control2: pt(121, 27.7))
                borderPath.addCurve(to: pt(64, 121), control1: pt(121, 100.3), control2: pt(100.3, 121))
                borderPath.addCurve(to: pt(7, 64), control1: pt(27.7, 121), control2: pt(7, 100.3))
                borderPath.addCurve(to: pt(64, 7), control1: pt(7, 27.7), control2: pt(27.7, 7))
                borderPath.closeSubpath()

                context.stroke(
                    borderPath,
                    with: .color(colors.logoStroke),
                    lineWidth: max(0.8, 1.5 * scale)
                )
            }

            // 双 N 圆头描边，水平蓝→青渐变（几何量自桌面版 nndesk-256.png）
            var nnPath = Path()
            nnPath.move(to: pt(27.8, 84.5))
            nnPath.addLine(to: pt(27.8, 43))
            nnPath.addLine(to: pt(57.5, 84.5))
            nnPath.addLine(to: pt(57.5, 43))
            nnPath.move(to: pt(70.5, 84.5))
            nnPath.addLine(to: pt(70.5, 43))
            nnPath.addLine(to: pt(100.3, 84.5))
            nnPath.addLine(to: pt(100.3, 43))
            context.stroke(
                nnPath,
                with: .linearGradient(
                    Gradient(colors: [colors.logoMainStart, colors.logoMainEnd]),
                    startPoint: pt(23, 64),
                    endPoint: pt(105, 64)
                ),
                style: StrokeStyle(lineWidth: 9.5 * scale, lineCap: .round, lineJoin: .round)
            )
        }
        .frame(width: size, height: size)
        .accessibilityLabel("nnDesk 品牌徽标")
    }
}
#endif
