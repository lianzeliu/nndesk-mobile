// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import NnDeskIOSCore
import SwiftUI

/// Tab 1「设备」列表页：展示收藏置顶/在线优先受控电脑卡片、同账号免密标签与空状态引导。
@MainActor
public struct DevicesTabView: View {
    @Environment(\.nnDeskColors) private var colors
    @Environment(\.nnDeskMotion) private var motion

    @Bindable private var container: AppContainer

    public init(container: AppContainer) {
        self.container = container
    }

    private var store: ConsoleStore {
        container.consoleStore
    }

    /// 按「收藏置顶 -> 在线优先 -> 名称」排序后的已绑定/同步电脑列表。
    private var sortedSavedDevices: [DeviceItem] {
        let base = store.savedDevices
        return base.sorted { lhs, rhs in
            if lhs.favorite != rhs.favorite { return lhs.favorite && !rhs.favorite }
            if lhs.status.isOnline != rhs.status.isOnline { return lhs.status.isOnline && !rhs.status.isOnline }
            return lhs.name.localizedCaseInsensitiveCompare(rhs.name) == .orderedAscending
        }
    }

    private var activeSessionEndpointLower: String? {
        guard container.hasActiveSession else { return nil }
        let ep = container.sessionStore.snapshot.targetEndpoint.trimmingCharacters(in: .whitespacesAndNewlines)
        return ep.isEmpty ? nil : ep.lowercased()
    }

    public var body: some View {
        ScrollView {
            LazyVStack(spacing: 12) {
                if sortedSavedDevices.isEmpty {
                    emptyGuideCard
                } else {
                    ForEach(sortedSavedDevices) { device in
                        deviceSummaryCard(device: device)
                    }

                }
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 14)
        }
        .refreshable {
            await store.refreshDevices()
        }
    }

    // MARK: - 受控电脑摘要卡片

    private func deviceSummaryCard(device: DeviceItem) -> some View {
        let isCurrentSessionTarget = activeSessionEndpointLower == device.endpointId.lowercased()
        let isOnline = device.reachable(activeSession: isCurrentSessionTarget)
        let cardShape = RoundedRectangle(cornerRadius: 12, style: .continuous)
        let borderColor = isCurrentSessionTarget ? colors.accent : colors.border

        return Button {
            container.openDeviceDetail(deviceId: device.deviceId)
        } label: {
            HStack(spacing: 12) {
                DeviceOsBadge(os: device.os, online: isOnline, size: 40)

                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 6) {
                        Text(device.name)
                            .font(.system(size: 16, weight: .semibold))
                            .foregroundStyle(colors.foreground)
                            .lineLimit(1)

                        if device.favorite {
                            Image(systemName: "star.fill")
                                .font(.system(size: 13))
                                .foregroundStyle(colors.warning)
                        }

                        if device.sameAccountTrusted {
                            AccentTagPill(text: "同账号")
                        }
                    }

                    Text(subtitleForDevice(device, activeSession: isCurrentSessionTarget))
                        .font(
                            isCurrentSessionTarget
                                ? .system(size: 12, weight: .medium)
                                : .system(size: 11, design: .monospaced)
                        )
                        .foregroundStyle(isCurrentSessionTarget ? colors.accent : colors.subtle)
                        .lineLimit(1)
                }
                .frame(maxWidth: .infinity, alignment: .leading)

                StatusPillView(
                    isOnline: isOnline,
                    offlineDetail: formatRelativeOfflineTime(lastSeenEpochSecs: device.lastSeenUnixSecs)
                )

                Image(systemName: "chevron.right")
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(colors.muted)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 13)
            .frame(minHeight: 74)
            .background(cardShape.fill(colors.surface))
            .overlay(cardShape.strokeBorder(borderColor, lineWidth: 1))
            .contentShape(cardShape)
        }
        .buttonStyle(.plain)
    }

    /// 生成设备卡片副标题：区分私网局域网地址（`LAN`）与公网穿透地址（`直连`），避免把公网 IP 误标为 `LAN`。
    private func subtitleForDevice(_ device: DeviceItem, activeSession: Bool) -> String {
        if activeSession {
            return "远控会话进行中 · 点击管理或进入"
        }
        let base: String
        if let firstAddr = device.lanAddresses.first, !firstAddr.isEmpty {
            let prefix = Self.isPrivateOrLocalAddress(firstAddr) ? "LAN" : "直连"
            base = "\(prefix) \(firstAddr)"
        } else {
            base = device.shortEndpointId
        }
        // 自定义 ID 放在副标题最前面，电脑名下直接能看到 ID（如「ID 666 · LAN …」）。
        if let alias = device.customAlias?.trimmingCharacters(in: .whitespacesAndNewlines),
           !alias.isEmpty {
            return base.isEmpty ? "ID \(alias)" : "ID \(alias) · \(base)"
        }
        return base
    }

    /// 判断 `host:port`（含 `[ipv6]:port`）是否属于 RFC1918 / 回环 / 链路本地等内网地址。
    private static func isPrivateOrLocalAddress(_ raw: String) -> Bool {
        let host: String
        if raw.hasPrefix("["), let close = raw.firstIndex(of: "]") {
            host = String(raw[raw.index(after: raw.startIndex)..<close]).lowercased()
        } else if let colon = raw.lastIndex(of: ":") {
            host = String(raw[..<colon]).lowercased()
        } else {
            host = raw.lowercased()
        }
        if host == "::1" || host.hasPrefix("fe80:") || host.hasPrefix("fc") || host.hasPrefix("fd") {
            return true
        }
        let octets = host.split(separator: ".").compactMap { Int($0) }
        guard octets.count == 4 else { return false }
        let (a, b) = (octets[0], octets[1])
        return a == 10
            || a == 127
            || (a == 172 && (16...31).contains(b))
            || (a == 192 && b == 168)
            || (a == 169 && b == 254)
    }

    // MARK: - 空状态引导卡

    private var emptyGuideCard: some View {
        let cardShape = RoundedRectangle(cornerRadius: 12, style: .continuous)
        let iconBgShape = RoundedRectangle(cornerRadius: 10, style: .continuous)

        return VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 12) {
                ZStack {
                    iconBgShape.fill(colors.accentSoft)
                    Image(systemName: "desktopcomputer")
                        .font(.system(size: 20, weight: .semibold))
                        .foregroundStyle(colors.accent)
                }
                .frame(width: 44, height: 44)

                VStack(alignment: .leading, spacing: 3) {
                    Text("添加你的第一台远程电脑")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(colors.foreground)

                    Text("同账号免密直连 · 常用应用 · 文件互传")
                        .font(.system(size: 12))
                        .foregroundStyle(colors.muted)
                }
            }

            Text("登录自建服务器即可自动同步名下全部受控电脑并开启免验证码直连；也可直接输入伙伴发来的 nnd1: 协助口令临时连接。")
                .font(.system(size: 14))
                .foregroundStyle(colors.muted)
                .fixedSize(horizontal: false, vertical: true)

            VStack(spacing: 10) {
                PrimaryActionButton(title: "登录自建服同步我的电脑") {
                    withAnimation(motion.transitionAnimation) {
                        store.selectedTab = .profile
                    }
                }

                OutlineActionButton(title: "输入协助口令远控他人") {
                    withAnimation(motion.transitionAnimation) {
                        store.selectedTab = .remoteAssist
                    }
                }
            }
        }
        .padding(18)
        .background(cardShape.fill(colors.surface))
        .overlay(cardShape.strokeBorder(colors.border, lineWidth: 1))
    }

}
#endif
