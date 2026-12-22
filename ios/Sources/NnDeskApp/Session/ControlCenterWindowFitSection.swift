// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import Foundation
import NnDeskIOSCore
import SwiftUI
import UIKit

/// 控制中心「单窗就地自适应」与远端窗口字号缩放（`A- / 100% / A+`）控件区块：
/// - 校验被控端 `supportsMobileViewportFit` 特性位：旧版被控端置灰禁用并明确提示「升级远端电脑至新版后可用」；
/// - 宿主机前手动拖窗触发 `mobileWindowFitUserOverridden` 时，展示 `>= 48pt` **`[重新接管适配]`** 按钮一键重发激活，无需反复开关两次；
/// - 提供 `>= 48pt` 热区的 `A- / 100% / A+` 远端字号缩放与一键还原全部窗口入口。
@MainActor
struct ControlCenterWindowFitSection: View {
    @Environment(\.nnDeskColors) private var colors
    @Environment(\.nnDeskMetrics) private var metrics
    @Environment(\.displayScale) private var displayScale

    @Bindable var store: RemoteSessionStore
    let containerSize: CGSize

    private var hostSupportsViewportFit: Bool {
        store.snapshot.capabilities.supportsMobileViewportFit
    }

    private var canControlWindow: Bool {
        hostSupportsViewportFit
            && store.snapshot.grantedFullControl
            && store.snapshot.interactionMode != .viewOnly
    }

    private var isTabletViewport: Bool {
        UIDevice.current.userInterfaceIdiom == .pad || min(containerSize.width, containerSize.height) >= 600
    }

    private var windowFitSubtitle: String {
        if !hostSupportsViewportFit {
            return "升级远端电脑至新版后可用"
        }
        if !store.snapshot.grantedFullControl {
            return "当前会话为只读观看授权，无法调整远端窗口"
        }
        if store.snapshot.interactionMode == .viewOnly {
            return "当前处于观看模式，切换到操控模式后可用"
        }
        if store.snapshot.mobileWindowFitUserOverridden {
            return "检测到远端电脑前有人手动调整窗口，已暂停自动适配"
        }
        if let detail = store.snapshot.mobileWindowFitDetail?.trimmingCharacters(in: .whitespacesAndNewlines),
           !detail.isEmpty
        {
            return detail
        }
        return "免虚拟屏驱动，自动将远端活动窗口贴合本机长宽比（Win / macOS 通用）"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ControlCenterSwitchRow(
                title: "单窗就地自适应",
                subtitle: windowFitSubtitle,
                isOn: hostSupportsViewportFit && store.snapshot.mobileWindowFitEnabled,
                // 已开启时观看模式下也必须能关掉；未开启则禁止开启。
                isEnabled: hostSupportsViewportFit
                    && (canControlWindow || store.snapshot.mobileWindowFitEnabled)
            ) { wantEnable in
                applyWindowFit(enabled: wantEnable)
            }

            if hostSupportsViewportFit && store.snapshot.mobileWindowFitUserOverridden {
                retakeWindowFitButton
            }

            HStack {
                Text("远端窗口缩放")
                    .font(.system(size: CGFloat(metrics.fontXs), weight: .medium))
                    .foregroundStyle(colors.subtle)

                Spacer()

                if store.snapshot.remoteFontZoomSteps != 0 {
                    let steps = store.snapshot.remoteFontZoomSteps
                    let sign = steps > 0 ? "+" : ""
                    Text("已调 \(sign)\(steps) 档")
                        .font(.system(size: CGFloat(metrics.monoXs), weight: .medium, design: .monospaced))
                        .monospacedDigit()
                        .foregroundStyle(colors.accent)
                }
            }

            let canFontZoom = canControlWindow && store.snapshot.mobileWindowFitEnabled
            HStack(spacing: 6) {
                fontZoomButton(title: "A-", highlighted: false) {
                    Task { await store.adjustRemoteFontZoom(delta: -1) }
                }
                .disabled(!canFontZoom)
                .opacity(canFontZoom ? 1 : 0.45)
                .accessibilityLabel("缩小远端窗口字号")

                fontZoomButton(
                    title: "100%",
                    highlighted: canFontZoom && store.snapshot.remoteFontZoomSteps == 0
                ) {
                    Task { await store.adjustRemoteFontZoom(delta: 0) }
                }
                .disabled(!canFontZoom)
                .opacity(canFontZoom ? 1 : 0.45)
                .accessibilityLabel("重置远端窗口字号为 100%")

                fontZoomButton(title: "A+", highlighted: false) {
                    Task { await store.adjustRemoteFontZoom(delta: 1) }
                }
                .disabled(!canFontZoom)
                .opacity(canFontZoom ? 1 : 0.45)
                .accessibilityLabel("放大远端窗口字号")
            }

            if hostSupportsViewportFit
                && (store.snapshot.mobileWindowFitEnabled
                    || store.snapshot.mobileWindowFitActive
                    || store.snapshot.remoteFontZoomSteps != 0)
            {
                restoreAllWindowsButton
            }
        }
    }

    private func applyWindowFit(enabled: Bool) {
        let widthPt = Int32(max(containerSize.width, 320).rounded())
        let heightPt = Int32(max(containerSize.height, 240).rounded())
        let dprX100 = Int32((max(displayScale, 1.0) * 100.0).rounded())
        let tablet = isTabletViewport
        Task {
            await store.setMobileWindowFit(
                enabled,
                canvasWidthPt: widthPt,
                canvasHeightPt: heightPt,
                devicePixelRatioX100: dprX100,
                isTablet: tablet
            )
        }
    }

    private var retakeWindowFitButton: some View {
        let shape = RoundedRectangle(cornerRadius: CGFloat(metrics.radiusCtrl), style: .continuous)
        let fg = canControlWindow ? colors.accent : colors.subtle
        return Button {
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
            applyWindowFit(enabled: true)
        } label: {
            HStack(spacing: 5) {
                Image(systemName: "arrow.up.left.and.down.right.magnifyingglass")
                    .font(.system(size: 13, weight: .semibold))
                Text("重新接管适配")
                    .font(.system(size: CGFloat(metrics.fontXs), weight: .semibold))
                    .lineLimit(1)
            }
            .foregroundStyle(fg)
            .frame(maxWidth: .infinity, minHeight: CGFloat(metrics.minTouchTarget))
            .background(shape.fill(colors.selected))
            .overlay(shape.strokeBorder(colors.accent.opacity(0.6), lineWidth: CGFloat(metrics.hairline)))
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .disabled(!canControlWindow)
    }

    private func fontZoomButton(
        title: String,
        highlighted: Bool,
        action: @escaping () -> Void
    ) -> some View {
        let shape = RoundedRectangle(cornerRadius: CGFloat(metrics.radiusCtrl), style: .continuous)
        let fg: Color = {
            if !canControlWindow { return colors.subtle }
            return highlighted ? colors.accent : colors.foreground
        }()

        return Button {
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
            action()
        } label: {
            Text(title)
                .font(.system(size: CGFloat(metrics.fontBody), weight: highlighted ? .semibold : .medium))
                .foregroundStyle(fg)
                .lineLimit(1)
                .frame(maxWidth: .infinity, minHeight: CGFloat(metrics.minTouchTarget))
                .background(shape.fill(highlighted ? colors.selected : colors.surfaceSubtle))
                .overlay(
                    shape.strokeBorder(
                        highlighted ? colors.accent : colors.borderStrong,
                        lineWidth: CGFloat(metrics.hairline)
                    )
                )
                .contentShape(shape)
        }
        .buttonStyle(.plain)
        .disabled(!canControlWindow)
    }

    private var restoreAllWindowsButton: some View {
        let shape = RoundedRectangle(cornerRadius: CGFloat(metrics.radiusCtrl), style: .continuous)
        return Button {
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
            Task { await store.restoreAllRemoteWindows() }
        } label: {
            HStack(spacing: 5) {
                Image(systemName: "arrow.uturn.backward.square")
                    .font(.system(size: 13, weight: .medium))
                Text("还原全部远端窗口与字号")
                    .font(.system(size: CGFloat(metrics.fontXs), weight: .medium))
                    .lineLimit(1)
            }
            .foregroundStyle(colors.muted)
            .frame(maxWidth: .infinity, minHeight: CGFloat(metrics.minTouchTarget))
            .background(shape.fill(colors.surfaceSubtle))
            .overlay(shape.strokeBorder(colors.border, lineWidth: CGFloat(metrics.hairline)))
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        // 还原是关闭动作：观看模式下也放行（按钮仅在有待还原项时出现）。
        .disabled(!hostSupportsViewportFit)
    }
}
#endif
