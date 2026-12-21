// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import SwiftUI

/// 柔和语义设备在线/离线状态胶囊（`● 在线` / `○ 离线`）。
@MainActor
public struct StatusPillView: View {
    @Environment(\.nnDeskColors) private var colors

    public let isOnline: Bool
    public let offlineDetail: String?

    public init(isOnline: Bool, offlineDetail: String? = nil) {
        self.isOnline = isOnline
        self.offlineDetail = offlineDetail
    }

    public var body: some View {
        let (pillBg, pillFg) = colors.statusPillColors(online: isOnline)
        let pillBorder = isOnline ? colors.successPillBorder : colors.border
        let textLabel: String = {
            if isOnline { return "在线" }
            if let detail = offlineDetail, !detail.isEmpty { return detail }
            return "离线"
        }()

        HStack(spacing: 5) {
            Circle()
                .fill(isOnline ? colors.successDot : colors.osOffline)
                .frame(width: 7, height: 7)

            Text(textLabel)
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(pillFg)
                .lineLimit(1)
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 4)
        .background(
            Capsule(style: .continuous)
                .fill(pillBg)
        )
        .overlay(
            Capsule(style: .continuous)
                .strokeBorder(pillBorder, lineWidth: 1)
        )
        .accessibilityLabel(isOnline ? "设备在线" : "设备\(textLabel)")
    }
}

/// 轻量语义标签胶囊（如 `同账号`、`LAN 实时发现`、`LAN 直连`）。
@MainActor
public struct AccentTagPill: View {
    @Environment(\.nnDeskColors) private var colors

    public let text: String
    public let isSuccess: Bool

    public init(text: String, isSuccess: Bool = false) {
        self.text = text
        self.isSuccess = isSuccess
    }

    public var body: some View {
        let fg = isSuccess ? colors.success : colors.accent
        let bg = isSuccess ? colors.success.opacity(0.12) : colors.accentSoft

        Text(text)
            .font(.system(size: 11, weight: .semibold))
            .foregroundStyle(fg)
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(
                Capsule(style: .continuous)
                    .fill(bg)
            )
    }
}

/// 唯一主操作实心苹果蓝按钮（满足 `>= 48pt` 最小触控热区）。
@MainActor
public struct PrimaryActionButton: View {
    @Environment(\.nnDeskColors) private var colors

    public let title: String
    public let systemImage: String?
    public let isLoading: Bool
    public let isDisabled: Bool
    public let action: () -> Void

    public init(
        title: String,
        systemImage: String? = nil,
        isLoading: Bool = false,
        isDisabled: Bool = false,
        action: @escaping () -> Void
    ) {
        self.title = title
        self.systemImage = systemImage
        self.isLoading = isLoading
        self.isDisabled = isDisabled
        self.action = action
    }

    public var body: some View {
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        let effectiveDisabled = isDisabled || isLoading

        Button(action: action) {
            HStack(spacing: 8) {
                if isLoading {
                    ProgressView()
                        .tint(colors.primaryForeground)
                        .controlSize(.small)
                } else if let systemImage {
                    Image(systemName: systemImage)
                        .font(.system(size: 15, weight: .semibold))
                }
                Text(title)
                    .font(.system(size: 15, weight: .semibold))
            }
            .foregroundStyle(effectiveDisabled ? colors.subtle : colors.primaryForeground)
            .frame(maxWidth: .infinity, minHeight: 48)
            .background(
                shape.fill(effectiveDisabled ? colors.hover : colors.accent)
            )
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .disabled(effectiveDisabled)
    }
}

/// 次要轮廓操作按钮（支持常规灰描边与危险红描边，满足 `>= 48pt` 触控热区）。
@MainActor
public struct OutlineActionButton: View {
    @Environment(\.nnDeskColors) private var colors

    public let title: String
    public let systemImage: String?
    public let isDanger: Bool
    public let isDisabled: Bool
    public let action: () -> Void

    public init(
        title: String,
        systemImage: String? = nil,
        isDanger: Bool = false,
        isDisabled: Bool = false,
        action: @escaping () -> Void
    ) {
        self.title = title
        self.systemImage = systemImage
        self.isDanger = isDanger
        self.isDisabled = isDisabled
        self.action = action
    }

    public var body: some View {
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)
        let fg: Color = {
            if isDisabled { return colors.subtle }
            return isDanger ? colors.danger : colors.foreground
        }()
        let border: Color = {
            if isDisabled { return colors.border }
            return isDanger ? colors.danger.opacity(0.45) : colors.borderStrong
        }()
        let bg: Color = isDanger && !isDisabled ? colors.dangerSoft : colors.surface

        Button(action: action) {
            HStack(spacing: 6) {
                if let systemImage {
                    Image(systemName: systemImage)
                        .font(.system(size: 14, weight: .medium))
                }
                Text(title)
                    .font(.system(size: 14, weight: .medium))
                    .lineLimit(1)
            }
            .foregroundStyle(fg)
            .padding(.horizontal, 14)
            .frame(maxWidth: .infinity, minHeight: 48)
            .background(shape.fill(bg))
            .overlay(shape.strokeBorder(border, lineWidth: 1))
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .disabled(isDisabled)
    }
}

/// 自适应流式多行胶囊布局（iOS 16+ `Layout` 协议实现，供「最近连接」胶囊自动折行）。
public struct FlowWrapLayout: Layout {
    public var horizontalSpacing: CGFloat
    public var verticalSpacing: CGFloat

    public init(horizontalSpacing: CGFloat = 8, verticalSpacing: CGFloat = 8) {
        self.horizontalSpacing = horizontalSpacing
        self.verticalSpacing = verticalSpacing
    }

    public func sizeThatFits(
        proposal: ProposedViewSize,
        subviews: Subviews,
        cache: inout ()
    ) -> CGSize {
        let maxWidth = proposal.width ?? .infinity
        let rows = computeRows(maxWidth: maxWidth, subviews: subviews)
        var totalHeight: CGFloat = 0
        var widestRow: CGFloat = 0
        for (index, row) in rows.enumerated() {
            widestRow = max(widestRow, row.width)
            totalHeight += row.height
            if index > 0 {
                totalHeight += verticalSpacing
            }
        }
        return CGSize(width: proposal.width ?? widestRow, height: totalHeight)
    }

    public func placeSubviews(
        in bounds: CGRect,
        proposal: ProposedViewSize,
        subviews: Subviews,
        cache: inout ()
    ) {
        let rows = computeRows(maxWidth: bounds.width, subviews: subviews)
        var cursorY = bounds.minY
        for row in rows {
            var cursorX = bounds.minX
            for item in row.items {
                let yOffset = cursorY + (row.height - item.size.height) * 0.5
                item.subview.place(
                    at: CGPoint(x: cursorX, y: yOffset),
                    anchor: .topLeading,
                    proposal: ProposedViewSize(item.size)
                )
                cursorX += item.size.width + horizontalSpacing
            }
            cursorY += row.height + verticalSpacing
        }
    }

    private struct PlacedItem {
        let subview: LayoutSubview
        let size: CGSize
    }

    private struct RowLine {
        var items: [PlacedItem] = []
        var width: CGFloat = 0
        var height: CGFloat = 0
    }

    private func computeRows(maxWidth: CGFloat, subviews: Subviews) -> [RowLine] {
        guard !subviews.isEmpty else { return [] }
        var rows: [RowLine] = []
        var current = RowLine()

        for subview in subviews {
            let ideal = subview.sizeThatFits(ProposedViewSize(width: maxWidth, height: nil))
            let neededWidth = current.items.isEmpty ? ideal.width : current.width + horizontalSpacing + ideal.width
            if !current.items.isEmpty && neededWidth > maxWidth {
                rows.append(current)
                current = RowLine(items: [PlacedItem(subview: subview, size: ideal)], width: ideal.width, height: ideal.height)
            } else {
                current.items.append(PlacedItem(subview: subview, size: ideal))
                current.width = neededWidth
                current.height = max(current.height, ideal.height)
            }
        }
        if !current.items.isEmpty {
            rows.append(current)
        }
        return rows
    }
}

/// 格式化离线设备「最后在线」相对时间文本。
public func formatRelativeOfflineTime(lastSeenEpochSecs: Int64?, nowEpochSecs: Int64 = Int64(Date().timeIntervalSince1970)) -> String? {
    guard let seen = lastSeenEpochSecs, seen > 0 else { return nil }
    let delta = max(0, nowEpochSecs - seen)
    if delta < 60 { return "离线 刚刚" }
    if delta < 3_600 { return "离线 \(delta / 60)m前" }
    if delta < 86_400 { return "离线 \(delta / 3_600)h前" }
    return "离线 \(delta / 86_400)d前"
}

/// 通用三段/两段主题感知分段选择器（满足 `>= 48pt` 触控热区）。
@MainActor
public struct SegmentedPreferencePicker<Item: Hashable>: View {
    @Environment(\.nnDeskColors) private var colors

    public let items: [Item]
    public let selected: Item
    public let label: (Item) -> String
    public let onSelect: (Item) -> Void

    public init(
        items: [Item],
        selected: Item,
        label: @escaping (Item) -> String,
        onSelect: @escaping (Item) -> Void
    ) {
        self.items = items
        self.selected = selected
        self.label = label
        self.onSelect = onSelect
    }

    public var body: some View {
        let outerShape = RoundedRectangle(cornerRadius: 9, style: .continuous)
        let innerShape = RoundedRectangle(cornerRadius: 7, style: .continuous)

        HStack(spacing: 4) {
            ForEach(items, id: \.self) { item in
                let isCurrent = item == selected
                Button {
                    onSelect(item)
                } label: {
                    Text(label(item))
                        .font(.system(size: 13, weight: isCurrent ? .semibold : .medium))
                        .foregroundStyle(isCurrent ? colors.foreground : colors.muted)
                        .lineLimit(1)
                        .frame(maxWidth: .infinity, minHeight: 48)
                        .background(
                            innerShape.fill(isCurrent ? colors.surface : NnDeskPalette.clear)
                        )
                        .overlay(
                            innerShape.strokeBorder(isCurrent ? colors.border : NnDeskPalette.clear, lineWidth: 1)
                        )
                        .contentShape(innerShape)
                }
                .buttonStyle(.plain)
            }
        }
        .padding(3)
        .frame(minHeight: 54)
        .background(outerShape.fill(colors.surfaceSubtle))
        .overlay(outerShape.strokeBorder(colors.border, lineWidth: 1))
    }
}

/// 通用双行说明开关设置行（满足 `>= 48pt` 最小高度）。
@MainActor
public struct PreferenceToggleRow: View {
    @Environment(\.nnDeskColors) private var colors

    public let title: String
    public let subtitle: String
    @Binding public var isOn: Bool

    public init(title: String, subtitle: String, isOn: Binding<Bool>) {
        self.title = title
        self.subtitle = subtitle
        self._isOn = isOn
    }

    public var body: some View {
        Toggle(isOn: $isOn) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.system(size: 14, weight: .medium))
                    .foregroundStyle(colors.foreground)

                Text(subtitle)
                    .font(.system(size: 12))
                    .foregroundStyle(colors.muted)
            }
        }
        .tint(colors.accent)
        .frame(minHeight: 48)
    }
}
#endif
