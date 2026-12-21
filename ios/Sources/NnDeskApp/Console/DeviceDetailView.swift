// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import NnDeskIOSCore
import SwiftUI

/// 指挥卡展示当前设备状态，其他设备的会话单独提供返回入口。
@MainActor
public struct DeviceDetailView: View {
    @Environment(\.nnDeskColors) private var colors
    @Environment(\.nnDeskMetrics) private var metrics

    @Bindable private var container: AppContainer
    private let deviceId: String

    /// 等待「更多」底部弹层完全退场后再顺次拉起的二级弹层动作（避免双 Sheet 同时呈现被 SwiftUI 静默吞掉）。
    private enum PendingSheetAfterMoreDismiss {
        case wol(DeviceItem)
        case auth(PendingAuthenticatedDeviceAction)
    }

    @State private var showMoreSheet: Bool = false
    @State private var pendingSheetAfterMoreDismiss: PendingSheetAfterMoreDismiss?
    @State private var showRenameAlert: Bool = false
    @State private var showWolSheet: Bool = false
    @State private var showDeleteConfirm: Bool = false
    @State private var pendingAuthAction: PendingAuthenticatedDeviceAction?
    @State private var credentialDraft: String = ""
    @State private var renameDraft: String = ""
    @State private var wolMacDraft: String = ""
    @State private var wolBroadcastDraft: String = ""
    @State private var wolPortDraft: String = "9"

    public init(container: AppContainer, deviceId: String) {
        self.container = container
        self.deviceId = deviceId
    }

    private var consoleStore: ConsoleStore {
        container.consoleStore
    }

    private var currentDevice: DeviceItem? {
        consoleStore.device(byId: deviceId)
    }

    public var body: some View {
        Group {
            if let device = currentDevice {
                detailContent(for: device)
            } else {
                missingDeviceFallback
            }
        }
        .onChange(of: deviceId) { resetDeviceState() }
        .onChange(of: currentDevice?.endpointId) { resetDeviceState() }
    }

    /// 先撤销延迟弹层动作，防止旧抽屉的 onDismiss 在新设备上再次弹出授权或 WoL 表单。
    private func resetDeviceState() {
        pendingSheetAfterMoreDismiss = nil
        showMoreSheet = false
        showRenameAlert = false
        showWolSheet = false
        showDeleteConfirm = false
        pendingAuthAction = nil
        credentialDraft = ""
        renameDraft = ""
        wolMacDraft = ""
        wolBroadcastDraft = ""
        wolPortDraft = "9"
    }

    /// 全部远端操作复用同设备授权。
    private func detailContent(for device: DeviceItem) -> some View {
        let canWol = device.hasWol || !(device.wolMac?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ?? true)
        let activeSessionForThisPeer = container.hasReusableActiveSession(for: device)
        let reachable = device.reachable(activeSession: activeSessionForThisPeer)

        return VStack(spacing: 0) {
            detailTopBar(device: device, isSessionOpen: activeSessionForThisPeer)

            if container.hasActiveSession && !activeSessionForThisPeer {
                let hostName = container.sessionStore.snapshot.remoteHostName.isEmpty
                    ? container.sessionStore.snapshot.targetEndpoint
                    : container.sessionStore.snapshot.remoteHostName
                ActiveSessionReturnStrip(
                    peerName: hostName,
                    onReturnSession: {
                        container.returnToActiveSession()
                    },
                    onDisconnect: {
                        Task {
                            await container.exitActiveSession()
                        }
                    }
                )
            }

            ScrollView {
                VStack(spacing: 22) {
                    DeviceCommandCard(device: device, reachable: reachable, active: activeSessionForThisPeer, sessionPhase: container.sessionStore.snapshot.phase, canWake: canWol, primary: {
                        if activeSessionForThisPeer { container.returnToActiveSession() }
                        else if reachable { requestAuthorizedAction(.enterDesktop(viewOnly: false), for: device) }
                        else if canWol { triggerWakeOnLan(for: device) }
                    }, secondary: {
                        if activeSessionForThisPeer { Task { await container.exitActiveSession() } }
                        else if reachable { requestAuthorizedAction(.enterDesktop(viewOnly: false, landscape: true), for: device) }
                        else { prepareWolSheet(for: device) }
                    })
                    DeviceToolCards(online: reachable,
                        watch: { requestAuthorizedAction(.enterDesktop(viewOnly: true), for: device) },
                        files: { requestAuthorizedAction(.openTool(.fileTransfer), for: device) },
                        power: { showMoreSheet = true }
                    )
                }
                .padding(.horizontal, 16)
                .padding(.top, 10)
                .padding(.bottom, 28)
                .frame(maxWidth: CGFloat(metrics.consoleMaxWidth))
                .frame(maxWidth: .infinity)
            }
        }
        .background(colors.surfaceSubtle.ignoresSafeArea())
        .sheet(isPresented: $showMoreSheet, onDismiss: {
            guard let pending = pendingSheetAfterMoreDismiss else { return }
            pendingSheetAfterMoreDismiss = nil
            switch pending {
            case .wol(let target):
                prepareWolSheet(for: target)
            case .auth(let action):
                credentialDraft = ""
                pendingAuthAction = action
            }
        }) {
            DeviceMoreActionsSheet(
                device: device, reachable: reachable,
                onDismiss: { showMoreSheet = false },
                onLockRemoteDesktop: {
                    showMoreSheet = false
                    requireOnline(device: device, feature: "远程锁屏") {
                        requestAuthorizedAction(.powerAction(.lockScreen), for: device, afterSheetDismiss: true)
                    }
                },
                onSendWakeOnLan: {
                    showMoreSheet = false
                    triggerWakeOnLan(for: device)
                },
                onConfigureWol: {
                    pendingSheetAfterMoreDismiss = .wol(device)
                    showMoreSheet = false
                },
                onConfirmRestart: {
                    showMoreSheet = false
                    requireOnline(device: device, feature: "远程重启") {
                        requestAuthorizedAction(.powerAction(.restart), for: device, afterSheetDismiss: true)
                    }
                },
                onConfirmShutdown: {
                    showMoreSheet = false
                    requireOnline(device: device, feature: "远程关机") {
                        requestAuthorizedAction(.powerAction(.shutdown), for: device, afterSheetDismiss: true)
                    }
                }
            )
            .presentationDetents([.medium, .large])
        }
        .sheet(item: $pendingAuthAction) { authAction in
            DeviceCredentialPromptSheet(
                deviceName: device.name,
                pendingAction: authAction,
                legacyServerMode: consoleStore.account.isLegacyServerMode && device.discoverySource == .saved,
                credentialDraft: $credentialDraft,
                onCancel: { pendingAuthAction = nil },
                onConfirm: { enteredCredential in
                    guard currentDevice.map(DeviceCredentialKey.init) == DeviceCredentialKey(device) else { return }
                    consoleStore.deviceAuthorization.remember(enteredCredential, for: device)
                    pendingAuthAction = nil
                    requestAuthorizedAction(authAction, for: device)
                }
            )
            .presentationDetents([.height(296), .medium])
        }
        .sheet(isPresented: $showWolSheet) {
            DeviceWolConfigSheet(
                macDraft: $wolMacDraft,
                broadcastDraft: $wolBroadcastDraft,
                portDraft: $wolPortDraft,
                onCancel: { showWolSheet = false },
                onSave: {
                    let macVal = wolMacDraft.trimmingCharacters(in: .whitespacesAndNewlines)
                    let bcastVal = wolBroadcastDraft.trimmingCharacters(in: .whitespacesAndNewlines)
                    let portVal = Int(wolPortDraft.trimmingCharacters(in: .whitespacesAndNewlines)) ?? 9
                    Task {
                        let ok = await consoleStore.configureWol(
                            deviceId: device.deviceId,
                            macAddress: macVal.isEmpty ? nil : macVal,
                            broadcastAddr: bcastVal.isEmpty ? nil : bcastVal,
                            port: portVal
                        )
                        if ok {
                            showWolSheet = false
                        }
                    }
                }
            )
            .presentationDetents([.medium])
        }
        .alert("重命名电脑", isPresented: $showRenameAlert) {
            TextField("输入备注名称", text: $renameDraft)
            Button("取消", role: .cancel) {}
            Button("保存") {
                let nextName = renameDraft.trimmingCharacters(in: .whitespacesAndNewlines)
                guard !nextName.isEmpty else { return }
                Task {
                    _ = await consoleStore.renameDevice(deviceId: device.deviceId, newName: nextName)
                }
            }
        } message: {
            Text("为「\(device.name)」设置便于区分的备注名称。")
        }
        .alert("删除设备", isPresented: $showDeleteConfirm) {
            Button("取消", role: .cancel) {}
            Button("删除", role: .destructive) {
                guard !container.hasReusableActiveSession(for: device) else { return }
                Task {
                    let deleted = await consoleStore.deleteDevice(deviceId: device.deviceId)
                    if deleted {
                        container.navigateBackToConsole()
                    }
                }
            }
        } message: {
            Text("确定将「\(device.name)」从设备列表中移除吗？移除后仍可通过账号同步或协助口令重新添加。")
        }
    }

    // MARK: - 设备管理

    /// 顶栏展示页面语境，设备身份留给指挥卡。
    private func detailTopBar(
        device: DeviceItem,
        isSessionOpen: Bool
    ) -> some View {
        HStack(spacing: 6) {
            Button {
                container.navigateBackToConsole()
            } label: {
                Image(systemName: "chevron.left")
                    .font(.system(size: 19, weight: .semibold))
                    .foregroundStyle(colors.foreground)
                    .frame(width: 48, height: 48)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("返回设备列表")

            Text("设备详情")
                .font(.system(size: 17, weight: .bold))
                .foregroundStyle(colors.foreground)
                .lineLimit(1)
                .truncationMode(.tail)

            Spacer(minLength: 4)

            Button {
                Task {
                    await consoleStore.toggleFavorite(deviceId: device.deviceId)
                }
            } label: {
                Image(systemName: device.favorite ? "star.fill" : "star")
                    .font(.system(size: 15, weight: .medium))
                    .foregroundStyle(device.favorite ? colors.warning : colors.muted)
                    .frame(width: 48, height: 48)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(device.favorite ? "取消收藏" : "设为收藏")

            Menu {
                if consoleStore.deviceAuthorization.credential(for: device, activeSession: false)?.isEmpty == false {
                    Button("清除本机缓存凭据") { consoleStore.deviceAuthorization.remember("", for: device) }
                }
                Button {
                    Task {
                        await consoleStore.refreshDevices()
                    }
                } label: {
                    Label("刷新状态", systemImage: "arrow.clockwise")
                }

                Button {
                    renameDraft = device.name
                    showRenameAlert = true
                } label: {
                    Label("重命名电脑", systemImage: "pencil")
                }

                Button {
                    Task {
                        await consoleStore.toggleFavorite(deviceId: device.deviceId)
                    }
                } label: {
                    Label(device.favorite ? "取消收藏置顶" : "设为收藏置顶", systemImage: device.favorite ? "star.slash" : "star")
                }

                Button {
                    prepareWolSheet(for: device)
                } label: {
                    Label("配置 WoL 物理地址", systemImage: "antenna.radiowaves.left.and.right")
                }

                Divider()

                Button(role: .destructive) {
                    showDeleteConfirm = true
                } label: {
                    Label(isSessionOpen ? "删除设备（远控中不可删）" : "删除设备", systemImage: "trash")
                }
                .disabled(isSessionOpen)
            } label: {
                Image(systemName: "ellipsis")
                    .font(.system(size: 17, weight: .semibold))
                    .foregroundStyle(colors.foreground)
                    .rotationEffect(.degrees(90))
                    .frame(width: 48, height: 48)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel("更多设备管理操作")
        }
        .padding(.leading, 4)
        .padding(.trailing, 8)
        .frame(height: CGFloat(metrics.topBarHeight))
        .background(colors.sidebar)
        .overlay(alignment: .bottom) { Rectangle().fill(colors.border).frame(height: 1) }
    }

    // MARK: - 异常回退与状态动作辅助

    private var missingDeviceFallback: some View {
        VStack(spacing: 14) {
            Text("该设备已不在列表中")
                .font(.system(size: 15, weight: .medium))
                .foregroundStyle(colors.muted)
            OutlineActionButton(title: "返回设备列表") {
                container.navigateBackToConsole()
            }
            .frame(width: 180)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(colors.surfaceSubtle.ignoresSafeArea())
    }

    private func requireOnline(device: DeviceItem, feature: String, action: () -> Void) {
        if device.reachable(activeSession: container.hasReusableActiveSession(for: device)) {
            action()
        } else {
            container.showToast("「\(device.name)」当前离线，无法打开\(feature)", style: .warning)
        }
    }

    private func prepareWolSheet(for device: DeviceItem) {
        wolMacDraft = device.wolMac ?? ""
        wolBroadcastDraft = device.wolBroadcast ?? ""
        wolPortDraft = String(device.wolPort ?? 9)
        showWolSheet = true
    }

    private func triggerWakeOnLan(for device: DeviceItem) {
        Task {
            _ = await consoleStore.wakeDevice(deviceId: device.deviceId)
        }
    }

    /// 执行前重新核对端点与在线状态，避免弹层等待期间向已被替换的主机发送凭据。
    private func requestAuthorizedAction(
        _ action: PendingAuthenticatedDeviceAction,
        for device: DeviceItem,
        afterSheetDismiss: Bool = false
    ) {
        guard let target = currentDevice, DeviceCredentialKey(target) == DeviceCredentialKey(device) else { return }
        guard target.reachable(activeSession: container.hasReusableActiveSession(for: target)) else {
            container.showToast("「\(target.name)」当前离线，需要设备在线", style: .warning)
            return
        }
        if let credential = consoleStore.deviceAuthorization.credential(for: target, activeSession: container.hasReusableActiveSession(for: target) && container.sessionStore.activeSessionHandle != nil) {
            executeAuthorizedAction(action, on: target, credential: credential)
            return
        }
        if afterSheetDismiss {
            pendingSheetAfterMoreDismiss = .auth(action)
        } else {
            credentialDraft = ""
            pendingAuthAction = action
        }
    }

    /// 授权后的统一分发点，创建工具目标时重新取得匹配会话的句柄。
    private func executeAuthorizedAction(
        _ action: PendingAuthenticatedDeviceAction,
        on device: DeviceItem,
        credential: String
    ) {
        Task {
            switch action {
            case .enterDesktop(let viewOnly, let landscape):
                await container.startDeviceSession(device, viewOnly: viewOnly, credential: credential, forceLandscape: landscape)
            case .openTool(let kind):
                await container.openStandaloneTool(kind, for: device, credential: credential)
            case .powerAction(let powerKind):
                _ = await container.sendDevicePowerAction(device: device, action: powerKind, credential: credential)
            }
        }
    }
}
#endif
