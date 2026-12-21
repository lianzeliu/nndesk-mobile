// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import NnDeskIOSCore
import SwiftUI

/// 原创几何操作系统图标徽章（Windows 蓝四宫格、macOS 极简显示器轮廓、Linux 暖橙命令行符号 `>_`）。
///
/// 设计原因与约束：
/// - 纯矢量 `Canvas` 自绘，零第三方商标版权风险且任意缩放锐利清晰；
/// - 离线态自动降饱和为 `colors.osOffline`，全部色彩取自 `@Environment(\.nnDeskColors)`。
@MainActor
public struct DeviceOsBadge: View {
    @Environment(\.nnDeskColors) private var colors

    public let os: DeviceOsKind
    public let online: Bool
    public let size: CGFloat

    public init(os: DeviceOsKind, online: Bool, size: CGFloat = 36) {
        self.os = os
        self.online = online
        self.size = size
    }

    private var iconTint: Color {
        guard online else { return colors.osOffline }
        switch os {
        case .windows:
            return colors.osWindows
        case .macOS:
            return colors.isDark ? colors.foreground : colors.osMacos
        case .linux:
            return colors.osLinux
        case .unknown:
            return colors.muted
        }
    }

    private var accessibilityOsName: String {
        switch os {
        case .windows: "Windows"
        case .macOS: "macOS"
        case .linux: "Linux"
        case .unknown: "电脑"
        }
    }

    public var body: some View {
        let boxShape = RoundedRectangle(cornerRadius: 8, style: .continuous)
        let tint = iconTint

        ZStack {
            boxShape
                .fill(colors.surfaceSubtle)
            boxShape
                .strokeBorder(colors.border, lineWidth: 1)

            Canvas { context, canvasSize in
                let w = canvasSize.width
                let h = canvasSize.height
                guard w > 0, h > 0 else { return }

                switch os {
                case .windows:
                    let gap = w * 0.11
                    let cellW = (w - gap) * 0.5
                    let cellH = (h - gap) * 0.5
                    let corner = w * 0.08
                    let rects = [
                        CGRect(x: 0, y: 0, width: cellW, height: cellH),
                        CGRect(x: cellW + gap, y: 0, width: cellW, height: cellH),
                        CGRect(x: 0, y: cellH + gap, width: cellW, height: cellH),
                        CGRect(x: cellW + gap, y: cellH + gap, width: cellW, height: cellH),
                    ]
                    for rect in rects {
                        context.fill(
                            Path(roundedRect: rect, cornerRadius: corner),
                            with: .color(tint)
                        )
                    }

                case .macOS:
                    let strokeWidth = max(1.4, w * 0.11)
                    let style = StrokeStyle(lineWidth: strokeWidth, lineCap: .round, lineJoin: .round)
                    let screenRect = CGRect(x: w * 0.06, y: h * 0.06, width: w * 0.88, height: h * 0.66)
                    context.stroke(
                        Path(roundedRect: screenRect, cornerRadius: w * 0.12),
                        with: .color(tint),
                        style: style
                    )
                    var stand = Path()
                    stand.move(to: CGPoint(x: w * 0.50, y: h * 0.72))
                    stand.addLine(to: CGPoint(x: w * 0.50, y: h * 0.91))
                    stand.move(to: CGPoint(x: w * 0.28, y: h * 0.91))
                    stand.addLine(to: CGPoint(x: w * 0.72, y: h * 0.91))
                    context.stroke(stand, with: .color(tint), style: style)

                case .linux:
                    let strokeWidth = max(1.5, w * 0.12)
                    let style = StrokeStyle(lineWidth: strokeWidth, lineCap: .round, lineJoin: .round)
                    var prompt = Path()
                    prompt.move(to: CGPoint(x: w * 0.14, y: h * 0.24))
                    prompt.addLine(to: CGPoint(x: w * 0.46, y: h * 0.50))
                    prompt.addLine(to: CGPoint(x: w * 0.14, y: h * 0.76))
                    prompt.move(to: CGPoint(x: w * 0.54, y: h * 0.76))
                    prompt.addLine(to: CGPoint(x: w * 0.88, y: h * 0.76))
                    context.stroke(prompt, with: .color(tint), style: style)

                case .unknown:
                    let strokeWidth = max(1.4, w * 0.11)
                    let style = StrokeStyle(lineWidth: strokeWidth, lineCap: .round, lineJoin: .round)
                    let rect = CGRect(x: w * 0.10, y: h * 0.16, width: w * 0.80, height: h * 0.68)
                    context.stroke(
                        Path(roundedRect: rect, cornerRadius: w * 0.12),
                        with: .color(tint),
                        style: style
                    )
                }
            }
            .frame(width: size * 0.52, height: size * 0.52)
        }
        .frame(width: size, height: size)
        .accessibilityLabel(accessibilityOsName)
    }
}
#endif
