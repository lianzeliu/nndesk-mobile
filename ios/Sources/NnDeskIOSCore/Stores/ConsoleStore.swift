// @author kongweiguang

import Foundation
import Observation

/// 三栏主控台（设备列表、独立设备详情、远程协助口令拆填、自建服账号与设置）状态容器。
@Observable
@MainActor
public final class ConsoleStore {
    public var selectedTab: ConsoleTab = .devices
    public internal(set) var devices: [DeviceItem] = [] {
        didSet {
            let identities = Set(devices.map(DeviceCredentialKey.init))
            for previous in oldValue where !identities.contains(DeviceCredentialKey(previous)) {
                deviceAuthorization.remember("", for: previous)
            }
        }
    }
    public internal(set) var isRefreshing: Bool = false

    // 远程协助表单与最近连接
    public var assistTicketDraft: String = ""
    public var assistCredentialDraft: String = ""
    public internal(set) var assistParsed: ParsedAssistTicket = ParsedAssistTicket()
    public internal(set) var assistError: String?
    public internal(set) var isConnectingAssist: Bool = false
    public internal(set) var recentPeers: [RecentPeerItem] = []

    // 自建服务器账号与偏好设置
    public var deviceAuthorization = DeviceAuthorization()
    public internal(set) var account: AccountSnapshot = AccountSnapshot() {
        didSet {
            if oldValue.signedIn != account.signedIn || oldValue.username != account.username || oldValue.serverUrl != account.serverUrl {
                deviceAuthorization = DeviceAuthorization()
            }
        }
    }
    public var serverUrlDraft: String = ""
    public var usernameDraft: String = ""
    public var passwordDraft: String = ""
    public var inviteCodeDraft: String = ""
    public internal(set) var serverProbe: ServerProbeSnapshot?
    public internal(set) var isProbingServer: Bool = false
    public internal(set) var isAccountBusy: Bool = false
    public internal(set) var accountError: String?
    public internal(set) var settings: AppPreferences = AppPreferences()
    public internal(set) var localEndpointId: String = ""
    public let appVersion: String = {
        // 仅在宿主为主应用 Bundle（com.nndesk.mobile）时读取 Info.plist，避免 macOS `swift test` 误读 xctest/Xcode 版本号。
        if Bundle.main.bundleIdentifier == "com.nndesk.mobile",
           let raw = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String {
            let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmed.isEmpty { return trimmed }
        }
        return "0.1.6"
    }()

    @ObservationIgnored var onToast: ((String, ToastStyle) -> Void)?
    @ObservationIgnored var backend: (any MobileBackendProtocol)?

    /// 已保存或同账号同步的受控电脑列表（收藏置顶 -> 在线优先由视图层排序）。
    public var savedDevices: [DeviceItem] {
        devices
    }

    public init(
        backend: (any MobileBackendProtocol)?
    ) {
        self.backend = backend
        if let backend {
            bindBackend(backend)
        }
    }

    /// 绑定已就绪的底层运行时并加载初始设备、账号与偏好快照。
    public func bindBackend(_ backend: any MobileBackendProtocol) {
        self.backend = backend
        self.localEndpointId = backend.localEndpointId()
        self.settings = backend.loadSettings()
        self.account = backend.accountSnapshot()
        if !account.serverUrl.isEmpty && serverUrlDraft.isEmpty {
            serverUrlDraft = account.serverUrl
        }
        if let user = account.username, usernameDraft.isEmpty {
            usernameDraft = user
        }
        self.recentPeers = backend.listRecentPeers()
        self.devices = (try? backend.listDevices()) ?? []
    }

    public func device(byId id: String) -> DeviceItem? {
        devices.first { $0.deviceId == id }
    }

    // MARK: - 设备管理

    /// 从底层重新拉取账号状态快照（用于冷启动后台会话恢复完成后刷新 UI 登录状态与草稿默认值）。
    public func refreshAccountSnapshot() {
        guard let backend else { return }
        account = backend.accountSnapshot()
        if !account.serverUrl.isEmpty && serverUrlDraft.isEmpty {
            serverUrlDraft = account.serverUrl
        }
        if let user = account.username, usernameDraft.isEmpty {
            usernameDraft = user
        }
    }

    /// 轻量刷新本地设备簿缓存（不发起远端 HTTP 同步、不触发顶部刷新指示器）。
    public func refreshLocalDevicesOnly() {
        guard let backend else { return }
        if let local = try? backend.listDevices() {
            devices = local
        }
        account = backend.accountSnapshot()
    }

    public func refreshDevices() async {
        guard let backend, !isRefreshing else { return }
        isRefreshing = true
        defer { isRefreshing = false }

        if account.signedIn {
            if let synced = try? await backend.syncAccountDevices() {
                devices = synced
                account = backend.accountSnapshot()
                return
            }
        }
        if let local = try? backend.listDevices() {
            devices = local
        }
        account = backend.accountSnapshot()
    }

    public func renameDevice(deviceId: String, newName: String) async -> Bool {
        guard let backend else { return false }
        let trimmed = newName.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            onToast?("电脑名称不能为空", .warning)
            return false
        }
        do {
            let updated = try await backend.renameDevice(deviceId: deviceId, newName: trimmed)
            replaceDeviceInList(updated)
            onToast?("已重命名为「\(updated.name)」", .success)
            return true
        } catch {
            onToast?(LiveRustTypeMappers.describeError(error), .error)
            return false
        }
    }

    public func toggleFavorite(deviceId: String) async {
        guard let backend, let target = device(byId: deviceId) else { return }
        do {
            let updated = try await backend.setDeviceFavorite(deviceId: deviceId, favorite: !target.favorite)
            devices = (try? backend.listDevices()) ?? devices.map { $0.deviceId == deviceId ? updated : $0 }
        } catch {
            onToast?(LiveRustTypeMappers.describeError(error), .error)
        }
    }

    public func configureWol(deviceId: String, macAddress: String?, broadcastAddr: String?, port: Int?) async -> Bool {
        guard let backend else { return false }
        do {
            let updated = try await backend.configureDeviceWol(
                deviceId: deviceId,
                macAddress: macAddress,
                broadcastAddr: broadcastAddr,
                port: port
            )
            replaceDeviceInList(updated)
            onToast?(updated.hasWol ? "已保存远程开机 MAC 配置" : "已清除远程开机配置", .success)
            return true
        } catch {
            onToast?(LiveRustTypeMappers.describeError(error), .error)
            return false
        }
    }

    public func wakeDevice(deviceId: String) async -> Bool {
        guard let backend else { return false }
        do {
            try await backend.wakeDevice(deviceId: deviceId)
            onToast?("已发送 Wake-on-LAN 唤醒魔术包", .success)
            return true
        } catch {
            onToast?(LiveRustTypeMappers.describeError(error), .error)
            return false
        }
    }

    public func deleteDevice(deviceId: String) async -> Bool {
        guard let backend else { return false }
        do {
            let removed = try await backend.deleteDevice(deviceId: deviceId)
            if removed {
                devices.removeAll { $0.deviceId == deviceId }
                onToast?("已从设备列表移除", .info)
            }
            return removed
        } catch {
            onToast?(LiveRustTypeMappers.describeError(error), .error)
            return false
        }
    }

    /// 从设备详情「更多」面板向在线受控电脑发送锁屏/重启/关机指令（建立轻量控制会话执行后自动断开）。
    public func sendDevicePowerAction(
        device: DeviceItem,
        action: RemotePowerActionKind,
        credential: String = ""
    ) async -> Bool {
        guard let backend else { return false }
        let resolvedAuth = ConnectionAuthKind.resolve(
            sameAccountTrusted: device.sameAccountTrusted,
            rawCredential: credential
        )
        let req = SessionConnectRequest(
            ticketOrEndpoint: device.endpointId,
            deviceId: device.deviceId,
            deviceName: device.name,
            directAddrs: device.lanAddresses,
            relayUrl: device.relayUrl,
            authKind: resolvedAuth.kind,
            credential: resolvedAuth.normalizedCredential,
            // 远端电源控制（锁屏/重启/关机）需要完整操控权限，不能以只读观看模式发起。
            initialInteractionMode: .mousePointer,
            qualityPreset: .smooth,
            targetFps: 30,
            audioEnabled: false
        )
        var tempSession: (any RemoteSessionClientProtocol)?
        do {
            let opened = try await backend.connectSession(request: req, callbacks: RemoteSessionCallbacks())
            tempSession = opened
            try await opened.sendPowerAction(action)
            try? await opened.disconnect(reason: "power_action_done")
            tempSession = nil
            onToast?("远端电源指令已送达", .success)
            return true
        } catch {
            deviceAuthorization.reject(error, submitted: credential, for: device)
            if let opened = tempSession {
                try? await opened.disconnect(reason: "power_action_failed")
            }
            onToast?(LiveRustTypeMappers.describeError(error), .error)
            return false
        }
    }

    func replaceDeviceInList(_ updated: DeviceItem) {
        if let idx = devices.firstIndex(where: { $0.deviceId == updated.deviceId }) {
            devices[idx] = updated
        }
    }

}
