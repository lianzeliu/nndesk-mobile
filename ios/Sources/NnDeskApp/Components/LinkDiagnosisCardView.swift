// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import Foundation
import NnDeskIOSCore
import NnDeskIOSPlatform
import SwiftUI
import UIKit

/// 白话链路诊断与一键排障复制卡片（控制中心 `336pt` 抽屉展开区与「我的」页双场景共享）：
/// - 头栏仅保留状态图标、单行标题与 `立即诊断 / 重新诊断` 触发钮（路径徽标下沉至指标首行），在 `284pt` 紧凑净宽下 100% 零折行；
/// - 扁平极简分层：剥离内层套娃重边框，直连健康态（`!suggestGuides`）默认收起代理软件与 AI 角色切换轨；
/// - 提供 `>= 48pt` 热区的 **`[复制直连规则]`** 与 **`[复制 AI 提示词]`** 按钮，带 `1.5s` 内联 `✓ 已复制` 即时反馈，100% 走 `NnDeskPalette`。
@MainActor
public struct LinkDiagnosisCardView: View {
    private enum CopiedFeedbackTarget: Equatable {
        case proxyRules
        case aiPrompt
    }

    @Environment(\.nnDeskColors) private var colors
    @Environment(\.nnDeskMetrics) private var metrics

    public let title: String
    public let diagnosis: LinkDiagnosisSnapshot?
    public let isDiagnosing: Bool
    public let errorMessage: String?
    public let compactInDrawer: Bool
    public let onRunDiagnosis: () -> Void
    public let onCopiedFeedback: (String) -> Void

    @State private var selectedFlavor: ProxyRuleFlavorKind = .clashMihomo
    @State private var selectedRole: AiTroubleshootPromptRole = .agent
    @State private var showFlavorOptions: Bool = false
    @State private var copiedTarget: CopiedFeedbackTarget?
    @State private var copiedResetTask: Task<Void, Never>?

    public init(
        title: String = "链路诊断",
        diagnosis: LinkDiagnosisSnapshot?,
        isDiagnosing: Bool,
        errorMessage: String? = nil,
        compactInDrawer: Bool = false,
        onRunDiagnosis: @escaping () -> Void,
        onCopiedFeedback: @escaping (String) -> Void
    ) {
        self.title = title
        self.diagnosis = diagnosis
        self.isDiagnosing = isDiagnosing
        self.errorMessage = errorMessage
        self.compactInDrawer = compactInDrawer
        self.onRunDiagnosis = onRunDiagnosis
        self.onCopiedFeedback = onCopiedFeedback
    }

    public var body: some View {
        let cardShape = RoundedRectangle(cornerRadius: CGFloat(metrics.radiusCtrl), style: .continuous)

        VStack(alignment: .leading, spacing: 10) {
            headerBar

            if let errorMessage, !errorMessage.isEmpty {
                Text(errorMessage)
                    .font(.system(size: CGFloat(metrics.fontXs)))
                    .foregroundStyle(colors.danger)
                    .fixedSize(horizontal: false, vertical: true)
            }

            if let report = diagnosis {
                diagnosisReportContent(report)
            } else if !isDiagnosing {
                Text(compactInDrawer
                    ? "点击右侧「立即诊断」执行 1.5s 无感探测，自动定位中继原因并生成直连规则。"
                    : "点击「立即诊断」免凭据检测本机 NAT、公网 IPv6 与虚拟网卡分流状态。")
                    .font(.system(size: CGFloat(metrics.fontXs)))
                    .foregroundStyle(colors.muted)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(compactInDrawer ? 10 : 12)
        .background(cardShape.fill(colors.surfaceSubtle))
        .onDisappear {
            copiedResetTask?.cancel()
            copiedResetTask = nil
        }
    }

    private func levelAccentColor(_ level: DiagHealthLevelKind) -> Color {
        switch level {
        case .good: colors.success
        case .warning: colors.warning
        case .critical: colors.danger
        }
    }

    private func levelSymbolName(_ level: DiagHealthLevelKind) -> String {
        switch level {
        case .good: "checkmark.shield.fill"
        case .warning: "exclamationmark.triangle.fill"
        case .critical: "xmark.octagon.fill"
        }
    }

    // MARK: - 顶部单行标题与诊断触发钮（284pt 抽屉净宽零折行）

    private var headerBar: some View {
        let btnShape = Capsule(style: .continuous)

        return HStack(spacing: 8) {
            if let report = diagnosis {
                Image(systemName: levelSymbolName(report.level))
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(levelAccentColor(report.level))
            } else {
                Image(systemName: "stethoscope")
                    .font(.system(size: 14, weight: .medium))
                    .foregroundStyle(colors.accent)
            }

            Text(title)
                .font(.system(size: CGFloat(metrics.fontBody), weight: .semibold))
                .foregroundStyle(colors.foreground)
                .lineLimit(1)

            Spacer(minLength: 4)

            Button {
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                onRunDiagnosis()
            } label: {
                HStack(spacing: 5) {
                    if isDiagnosing {
                        ProgressView()
                            .tint(colors.accent)
                            .controlSize(.mini)
                    } else {
                        Image(systemName: "waveform.path.ecg")
                            .font(.system(size: 11, weight: .semibold))
                    }
                    Text(isDiagnosing ? "诊断中…" : (diagnosis == nil ? "立即诊断" : "重新诊断"))
                        .font(.system(size: CGFloat(metrics.fontXs), weight: .semibold))
                        .lineLimit(1)
                }
                .fixedSize(horizontal: true, vertical: false)
                .foregroundStyle(isDiagnosing ? colors.muted : colors.accent)
                .padding(.horizontal, 11)
                .frame(height: 30)
                .background(btnShape.fill(colors.surface))
                .overlay(btnShape.strokeBorder(colors.border, lineWidth: CGFloat(metrics.hairline)))
                .frame(minHeight: CGFloat(metrics.minTouchTarget))
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(isDiagnosing)
        }
    }

    // MARK: - 白话结论、路径徽标指标行与内联反馈复制按钮

    @ViewBuilder
    private func diagnosisReportContent(_ report: LinkDiagnosisSnapshot) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(report.headline)
                .font(.system(size: CGFloat(metrics.fontBody), weight: .semibold))
                .foregroundStyle(colors.foreground)
                .fixedSize(horizontal: false, vertical: true)

            if !report.detail.isEmpty {
                Text(report.detail)
                    .font(.system(size: CGFloat(metrics.fontXs)))
                    .foregroundStyle(colors.muted)
                    .fixedSize(horizontal: false, vertical: true)
            }

            metricsSummaryBlock(report)

            if showFlavorOptions || report.suggestGuides {
                flavorAndRolePickers
            } else {
                Button {
                    showFlavorOptions = true
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "slider.horizontal.3")
                            .font(.system(size: 11, weight: .medium))
                        Text("选择代理软件与 AI 模式（默认 \(selectedFlavor.displayTitle) / \(selectedRole.displayTitle)）")
                            .font(.system(size: CGFloat(metrics.fontMicro), weight: .medium))
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .foregroundStyle(colors.muted)
                    .frame(maxWidth: .infinity, minHeight: CGFloat(metrics.minTouchTarget), alignment: .leading)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }

            HStack(spacing: 8) {
                copyActionButton(
                    icon: "shield.lefthalf.filled",
                    title: "复制直连规则",
                    copied: copiedTarget == .proxyRules
                ) {
                    let rules = report.proxyRulesText(for: selectedFlavor)
                    guard !rules.isEmpty else {
                        onCopiedFeedback("当前无需额外代理分流规则")
                        return
                    }
                    IosPasteboardBridge.writePlainText(rules)
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    triggerInlineCopiedState(.proxyRules)
                    onCopiedFeedback("已复制 \(selectedFlavor.displayTitle) 直连规则")
                }

                copyActionButton(
                    icon: "sparkles",
                    title: "复制 AI 提示词",
                    copied: copiedTarget == .aiPrompt
                ) {
                    let prompt = report.aiPromptText(for: selectedRole)
                    guard !prompt.isEmpty else {
                        onCopiedFeedback("暂无可复制的排障提示词")
                        return
                    }
                    IosPasteboardBridge.writePlainText(prompt)
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    triggerInlineCopiedState(.aiPrompt)
                    onCopiedFeedback("已复制 AI 排障提示词（\(selectedRole.displayTitle)）")
                }
            }
        }
    }

    @ViewBuilder
    private func metricsSummaryBlock(_ report: LinkDiagnosisSnapshot) -> some View {
        let ipv6Tag = report.localEnv.hasGlobalIpv6 ? "IPv6 已就绪" : "无公网 IPv6"
        let tunTag = report.localEnv.tunInterface.map { " · TUN(\($0))" } ?? ""

        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 6) {
                Text(report.pathMode.badgeText)
                    .font(.system(size: CGFloat(metrics.fontMicro), weight: .semibold))
                    .foregroundStyle(levelAccentColor(report.level))
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
                    .padding(.horizontal, 7)
                    .padding(.vertical, 2)
                    .background(Capsule(style: .continuous).fill(colors.selected))

                if report.rttAvgMs > 0 || report.uplinkMbps > 0 || report.downlinkMbps > 0 {
                    let lossStr = String(format: "%.1f", report.lossPercent)
                    Text("RTT \(report.rttAvgMs)ms · 抖动 \(report.jitterMs)ms · 丢包 \(lossStr)%")
                        .font(.system(size: CGFloat(metrics.monoXs), design: .monospaced))
                        .monospacedDigit()
                        .foregroundStyle(colors.muted)
                        .lineLimit(1)
                        .minimumScaleFactor(0.8)
                }
            }

            if report.uplinkMbps > 0 || report.downlinkMbps > 0 {
                let upStr = String(format: "%.1f", report.uplinkMbps)
                let downStr = String(format: "%.1f", report.downlinkMbps)
                Text("实测吞吐：↑\(upStr) Mbps / ↓\(downStr) Mbps")
                    .font(.system(size: CGFloat(metrics.monoXs), design: .monospaced))
                    .monospacedDigit()
                    .foregroundStyle(colors.muted)
                    .fixedSize(horizontal: false, vertical: true)
            }

            Text("本机：\(report.localEnv.natLabelZh) · \(ipv6Tag)\(tunTag)")
                .font(.system(size: CGFloat(metrics.monoXs), design: .monospaced))
                .foregroundStyle(colors.muted)
                .fixedSize(horizontal: false, vertical: true)

            if report.pathMode != .unknown, let remoteAddr = report.remoteAddr, !remoteAddr.isEmpty {
                let remoteIpv6 = report.remoteEnv.hasGlobalIpv6 ? "IPv6✓" : "IPv6—"
                Text("对端：\(remoteAddr) · \(report.remoteEnv.natLabelZh) · \(remoteIpv6)")
                    .font(.system(size: CGFloat(metrics.monoXs), design: .monospaced))
                    .foregroundStyle(colors.muted)
                    .fixedSize(horizontal: false, vertical: true)
            } else if report.pathMode == .unknown, let relayAddr = report.remoteAddr, !relayAddr.isEmpty {
                Text("自建服中继：\(relayAddr)")
                    .font(.system(size: CGFloat(metrics.monoXs), design: .monospaced))
                    .foregroundStyle(colors.subtle)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }

    private var flavorAndRolePickers: some View {
        let trackShape = RoundedRectangle(cornerRadius: CGFloat(metrics.radiusCtrl), style: .continuous)

        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 3) {
                ForEach(ProxyRuleFlavorKind.allCases, id: \.rawValue) { flavor in
                    flatTrackOption(title: flavor.displayTitle, selected: selectedFlavor == flavor) {
                        selectedFlavor = flavor
                    }
                }
            }
            .padding(3)
            .background(trackShape.fill(colors.surface))

            HStack(spacing: 3) {
                ForEach(AiTroubleshootPromptRole.allCases, id: \.rawValue) { role in
                    flatTrackOption(title: role.displayTitle, selected: selectedRole == role) {
                        selectedRole = role
                    }
                }
            }
            .padding(3)
            .background(trackShape.fill(colors.surface))
        }
    }

    private func flatTrackOption(title: String, selected: Bool, action: @escaping () -> Void) -> some View {
        let shape = RoundedRectangle(cornerRadius: CGFloat(metrics.radiusSm), style: .continuous)
        return Button(action: action) {
            Text(title)
                .font(.system(size: CGFloat(metrics.fontXs), weight: selected ? .semibold : .medium))
                .foregroundStyle(selected ? colors.accent : colors.muted)
                .lineLimit(1)
                .minimumScaleFactor(0.8)
                .padding(.horizontal, 4)
                .frame(maxWidth: .infinity, minHeight: CGFloat(metrics.minTouchTarget))
                .background(shape.fill(selected ? colors.selected : NnDeskPalette.clear))
                .contentShape(shape)
        }
        .buttonStyle(.plain)
    }

    private func copyActionButton(
        icon: String,
        title: String,
        copied: Bool,
        action: @escaping () -> Void
    ) -> some View {
        let shape = RoundedRectangle(cornerRadius: CGFloat(metrics.radiusCtrl), style: .continuous)
        let fgColor = copied ? colors.success : colors.foreground
        let strokeColor = copied ? colors.success.opacity(0.6) : colors.border

        return Button(action: action) {
            HStack(spacing: 4) {
                Image(systemName: copied ? "checkmark" : icon)
                    .font(.system(size: 11, weight: .semibold))
                Text(copied ? "已复制" : title)
                    .font(.system(size: CGFloat(metrics.fontXs), weight: .semibold))
                    .lineLimit(1)
            }
            .foregroundStyle(fgColor)
            .padding(.horizontal, 8)
            .frame(maxWidth: .infinity, minHeight: CGFloat(metrics.minTouchTarget))
            .background(shape.fill(colors.surface))
            .overlay(shape.strokeBorder(strokeColor, lineWidth: CGFloat(metrics.hairline)))
            .contentShape(shape)
        }
        .buttonStyle(.plain)
    }

    private func triggerInlineCopiedState(_ target: CopiedFeedbackTarget) {
        copiedResetTask?.cancel()
        copiedTarget = target
        copiedResetTask = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(1500))
            guard !Task.isCancelled else { return }
            if copiedTarget == target {
                copiedTarget = nil
            }
        }
    }
}
#endif
