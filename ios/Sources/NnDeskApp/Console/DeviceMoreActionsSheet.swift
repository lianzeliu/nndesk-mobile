// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import NnDeskIOSCore
import SwiftUI

/// 设备详情页点击 `更多(⊞)` 弹出的底部动作面板：
/// 收拢锁定远端桌面，以及带二次确认的远程重启与关机。
@MainActor
public struct DeviceMoreActionsSheet: View {
    @Environment(\.nnDeskColors) private var colors

    public let reachable: Bool
    public let device: DeviceItem
    public let onDismiss: () -> Void
    public let onLockRemoteDesktop: () -> Void
    public let onConfirmRestart: () -> Void
    public let onConfirmShutdown: () -> Void

    @State private var pendingPowerConfirm: RemotePowerActionKind?

    /// 仅传入运维动作，重启和关机须经面板内的二次确认。
    public init(
        device: DeviceItem,
        reachable: Bool,
        onDismiss: @escaping () -> Void,
        onLockRemoteDesktop: @escaping () -> Void,
        onConfirmRestart: @escaping () -> Void,
        onConfirmShutdown: @escaping () -> Void
    ) {
        self.reachable = reachable
        self.device = device
        self.onDismiss = onDismiss
        self.onLockRemoteDesktop = onLockRemoteDesktop
        self.onConfirmRestart = onConfirmRestart
        self.onConfirmShutdown = onConfirmShutdown
    }


    public var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("电源与运维 · \(device.name)")
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(colors.foreground)
                    .lineLimit(1)

                Spacer()

                Button(action: onDismiss) {
                    Image(systemName: "xmark.circle.fill")
                        .font(.system(size: 20))
                        .foregroundStyle(colors.muted)
                        .frame(width: 48, height: 48)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("关闭面板")
            }
            .padding(.leading, 8)

            sheetRow(
                systemImage: "lock",
                title: "锁定远端桌面",
                subtitle: "立即锁定被控电脑系统屏幕防止旁人窥视",
                tint: reachable ? colors.muted : colors.subtle,
                titleColor: reachable ? colors.foreground : colors.subtle,
                action: onLockRemoteDesktop
            )



            Rectangle()
                .fill(colors.border)
                .frame(height: 1)
                .padding(.vertical, 4)

            sheetRow(
                systemImage: "arrow.clockwise.circle",
                title: "重启远端电脑…",
                subtitle: "需二次确认，重启后等待主机重新上线",
                tint: reachable ? colors.warning : colors.subtle,
                titleColor: reachable ? colors.warning : colors.subtle
            ) {
                guard reachable else {
                    onConfirmRestart()
                    return
                }
                pendingPowerConfirm = .restart
            }

            sheetRow(
                systemImage: "power",
                title: "关闭远端电脑…",
                subtitle: "需二次确认，关机后需物理开机",
                tint: reachable ? colors.danger : colors.subtle,
                titleColor: reachable ? colors.danger : colors.subtle
            ) {
                guard reachable else {
                    onConfirmShutdown()
                    return
                }
                pendingPowerConfirm = .shutdown
            }

            Spacer(minLength: 8)
        }
        .padding(.horizontal, 16)
        .padding(.top, 10)
        .padding(.bottom, 18)
        .background(colors.surface.ignoresSafeArea())
        .alert(
            pendingPowerConfirm == .restart ? "确认重启远端电脑？" : "确认关闭远端电脑？",
            isPresented: Binding(
                get: { pendingPowerConfirm != nil },
                set: { if !$0 { pendingPowerConfirm = nil } }
            )
        ) {
            Button("取消", role: .cancel) {
                pendingPowerConfirm = nil
            }
            Button(
                pendingPowerConfirm == .restart ? "确认重启" : "确认关机",
                role: .destructive
            ) {
                let action = pendingPowerConfirm
                pendingPowerConfirm = nil
                if action == .restart {
                    onConfirmRestart()
                } else if action == .shutdown {
                    onConfirmShutdown()
                }
            }
        } message: {
            Text(
                pendingPowerConfirm == .restart
                    ? "确定立即重启「\(device.name)」吗？远端未保存的工作可能会丢失。"
                    : "确定立即关闭「\(device.name)」吗？关机后需物理电源重新开机。"
            )
        }
    }

    private func sheetRow(
        systemImage: String,
        title: String,
        subtitle: String,
        tint: Color,
        titleColor: Color,
        action: @escaping () -> Void
    ) -> some View {
        let shape = RoundedRectangle(cornerRadius: 10, style: .continuous)

        return Button(action: action) {
            HStack(spacing: 12) {
                Image(systemName: systemImage)
                    .font(.system(size: 19, weight: .medium))
                    .foregroundStyle(tint)
                    .frame(width: 26)

                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.system(size: 14, weight: .medium))
                        .foregroundStyle(titleColor)

                    Text(subtitle)
                        .font(.system(size: 12))
                        .foregroundStyle(colors.muted)
                        .lineLimit(1)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .frame(minHeight: 54)
            .contentShape(shape)
        }
        .buttonStyle(.plain)
    }
}

#endif
