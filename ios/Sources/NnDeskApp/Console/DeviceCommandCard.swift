// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import NnDeskIOSCore
import SwiftUI

/// 本机连接优先于发现状态，使正在使用的会话总有返回和断开入口。
struct DeviceCommandCard: View {
    @Environment(\.nnDeskColors) private var colors
    let device: DeviceItem
    let reachable: Bool
    let active: Bool
    let sessionPhase: SessionPhaseKind
    let canWake: Bool
    let primary: () -> Void
    let secondary: () -> Void

    private var lastSeen: String? { formatRelativeOfflineTime(lastSeenEpochSecs: device.lastSeenUnixSecs) }
    private var metadata: String {
        var parts: [String] = []
        switch device.os {
        case .windows: parts.append("Windows")
        case .macOS: parts.append("macOS")
        case .linux: parts.append("Linux")
        case .unknown: break
        }
        if let alias = device.customAlias?.trimmingCharacters(in: .whitespacesAndNewlines),
           !alias.isEmpty { parts.append("ID \(alias)") }
        if !reachable { parts.append(lastSeen ?? "离线") }
        else if device.discoverySource == .saved && device.sameAccountTrusted { parts.append("账号同步") }
        let address = device.lanAddresses.first { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        let identity = (reachable ? address : nil) ?? device.shortEndpointId
        if !identity.isEmpty { parts.append(identity) }
        if canWake { parts.append("已配 WoL") }
        return parts.joined(separator: " · ")
    }

    var body: some View {
        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 12) {
                HStack(spacing: 10) {
                    DeviceOsBadge(os: device.os, online: reachable, size: 44)
                    VStack(alignment: .leading, spacing: 4) {
                        HStack(spacing: 6) {
                            Text(device.name).font(.headline).foregroundStyle(colors.foreground)
                                .lineLimit(1).truncationMode(.tail)
                            StatusPillView(isOnline: reachable, offlineDetail: lastSeen).fixedSize()
                        }
                        if !metadata.isEmpty {
                            Text(metadata).font(.caption).foregroundStyle(colors.muted)
                                .lineLimit(1).truncationMode(.tail)
                        }
                    }
                    Spacer(minLength: 0)
                }
                HStack(spacing: 8) {
                    actionButton(active ? "返回远控画面" : reachable ? "连接桌面" : canWake ? "局域网唤醒" : "设备离线",
                                 symbol: reachable || active ? "display" : "power", filled: true, action: primary)
                        .disabled(!active && !reachable && !canWake)
                    actionButton(active ? "断开连接" : reachable ? "横屏连接" : canWake ? "配置 WoL" : "配置远程开机",
                                 symbol: active ? "xmark" : reachable ? "rectangle.landscape" : "gearshape",
                                 filled: reachable && !active, action: secondary)
                }
            }
            .padding(14)
            if active {
                Rectangle().fill(colors.border).frame(height: 1)
                HStack(spacing: 6) {
                    Image(systemName: "display").foregroundStyle(colors.accent)
                    Text(sessionPhase.statusLabel).foregroundStyle(colors.foreground)
                    Spacer(minLength: 0)
                    Text("端到端加密").foregroundStyle(colors.muted)
                }
                .font(.caption).padding(.horizontal, 14).padding(.vertical, 8)
                .background(colors.accentSoft)
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 12))
        .background(colors.surface, in: RoundedRectangle(cornerRadius: 12))
        .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(active ? colors.accent.opacity(0.42) : colors.border, lineWidth: 1))
    }

    /// 主次按钮共享触控尺寸，离线与断连状态分别取中性和危险语义。
    private func actionButton(_ title: String, symbol: String, filled: Bool, action: @escaping () -> Void) -> some View {
        let disabled = filled && !active && !reachable && !canWake
        let tint = disabled ? colors.subtle : filled ? colors.primaryForeground : active ? colors.danger : colors.foreground
        let fill = disabled ? colors.hover : filled ? colors.accent : active ? colors.dangerSoft : colors.surface
        let border = filled ? fill : active ? colors.danger.opacity(0.35) : colors.borderStrong
        let shape = RoundedRectangle(cornerRadius: 8)
        return Button(action: action) {
            HStack(spacing: 5) { Image(systemName: symbol); Text(title).lineLimit(1).minimumScaleFactor(0.85) }
                .font(.subheadline.weight(.medium)).foregroundStyle(tint)
                .frame(maxWidth: .infinity, minHeight: 48)
                .background(fill, in: shape)
                .overlay(shape.strokeBorder(border, lineWidth: 1))
                .contentShape(Rectangle())
        }.buttonStyle(.plain)
    }
}

/// 工具入口在所有视口保持相同位置，离线时弱化需连接的工具。
struct DeviceToolCards: View {
    @Environment(\.nnDeskColors) private var colors
    let online: Bool
    let watch: () -> Void
    let files: () -> Void
    let power: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("快捷工具").font(.headline).foregroundStyle(colors.foreground)
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: 2), spacing: 8) {
                tool("观看模式", "只看不控", "eye", action: watch)
                tool("文件传输", "文件管理", "folder", action: files)
                tool("电源与运维", "锁屏与唤醒", "power", requiresOnline: false, action: power)
            }
        }
    }

    /// 离线仅弱化需要连接的工具，整卡仍可点击以解释上线条件。
    private func tool(_ title: String, _ subtitle: String, _ symbol: String, requiresOnline: Bool = true, action: @escaping () -> Void) -> some View {
        let dimmed = requiresOnline && !online
        return Button(action: action) {
            HStack(spacing: 0) {
                Image(systemName: symbol).font(.system(size: 18)).foregroundStyle(dimmed ? colors.subtle : colors.accent)
                    .frame(width: 36, height: 36)
                    .background(dimmed ? colors.surfaceSubtle : colors.accentSoft, in: RoundedRectangle(cornerRadius: 8))
                    .padding(.trailing, 10)
                VStack(alignment: .leading, spacing: 3) {
                    Text(title).font(.subheadline.weight(.semibold)).foregroundStyle(dimmed ? colors.muted : colors.foreground)
                    Text(subtitle).font(.caption).foregroundStyle(dimmed ? colors.subtle : colors.muted)
                        .lineLimit(1).truncationMode(.tail)
                }.fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
                Image(systemName: "chevron.right").font(.system(size: 14)).foregroundStyle(colors.subtle)
            }.padding(12).frame(maxWidth: .infinity, minHeight: 68, maxHeight: .infinity)
                .background(colors.surface, in: RoundedRectangle(cornerRadius: 12))
                .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(colors.border, lineWidth: 1))
                .contentShape(Rectangle())
        }.buttonStyle(.plain)
    }
}
#endif
