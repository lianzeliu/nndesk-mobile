// @author kongweiguang

import Foundation
import NnDeskMobileCore

// MARK: - 文件传输与端口映射 UniFFI 适配器

final class RustTransferListenerBridge: MobileTransferListener {
    private let onUpdated: @Sendable ([FileTransferTaskItem]) -> Void

    init(onUpdated: @escaping @Sendable ([FileTransferTaskItem]) -> Void) {
        self.onUpdated = onUpdated
    }

    func onTransfersUpdated(items: [MobileTransferItem]) {
        onUpdated(items.map(LiveRustTypeMappers.toTransferItem))
    }
}

final class LiveRustFileTransferAdapter: FileTransferClientProtocol {
    private let inner: MobileFileTransferClient

    init(inner: MobileFileTransferClient) {
        self.inner = inner
    }

    func listRemoteRoots() async throws -> RemoteDirectoryListing {
        LiveRustTypeMappers.toDirectoryListing(try await inner.listRemoteRoots())
    }

    func listRemoteDir(path: String) async throws -> RemoteDirectoryListing {
        LiveRustTypeMappers.toDirectoryListing(try await inner.listRemoteDir(path: path))
    }

    func createRemoteDir(parentPath: String, name: String) async throws -> String {
        try await inner.createRemoteDir(parentPath: parentPath, name: name)
    }

    func enqueueUpload(localFilePath: String, displayFileName: String?, remoteDirPath: String) async throws -> String {
        try await inner.enqueueUpload(
            localFilePath: localFilePath,
            displayFileName: displayFileName,
            remoteDirPath: remoteDirPath
        )
    }

    func enqueueDownload(remoteFilePath: String, localDestPath: String) async throws -> String {
        try await inner.enqueueDownload(remoteFilePath: remoteFilePath, localDestPath: localDestPath)
    }

    func cancelTransfer(transferId: String) {
        inner.cancelTransfer(transferId: transferId)
    }

    func retryTransfer(transferId: String) async throws -> String {
        try await inner.retryTransfer(transferId: transferId)
    }

    func clearCompletedTransfers() {
        inner.clearCompletedTransfers()
    }

    func listTransfers() -> [FileTransferTaskItem] {
        inner.listTransfers().map(LiveRustTypeMappers.toTransferItem)
    }

    func closeClient() async {
        await inner.closeClient()
    }
}

final class RustPortForwardListenerBridge: MobilePortForwardListener {
    private let onUpdated: @Sendable ([PortForwardTunnelItem]) -> Void

    init(onUpdated: @escaping @Sendable ([PortForwardTunnelItem]) -> Void) {
        self.onUpdated = onUpdated
    }

    func onTunnelsUpdated(tunnels: [MobilePortForwardTunnel]) {
        onUpdated(tunnels.map(LiveRustTypeMappers.toTunnelItem))
    }
}

final class LiveRustPortForwardAdapter: PortForwardClientProtocol {
    private let inner: MobilePortForwardClient

    init(inner: MobilePortForwardClient) {
        self.inner = inner
    }

    func checkLocalPort(_ preferredPort: Int) -> LocalPortCheckResult {
        LiveRustTypeMappers.toLocalPortCheck(inner.checkLocalPort(preferredPort: Int32(preferredPort)))
    }

    func suggestLocalPort(remotePort: Int) -> Int {
        Int(inner.suggestLocalPort(remotePort: Int32(remotePort)))
    }

    func listTunnels() -> [PortForwardTunnelItem] {
        inner.listTunnels().map(LiveRustTypeMappers.toTunnelItem)
    }

    func addTunnel(name: String, localPort: Int, remoteHost: String, remotePort: Int) async throws -> PortForwardTunnelItem {
        LiveRustTypeMappers.toTunnelItem(
            try await inner.addTunnel(
                name: name,
                localPort: Int32(localPort),
                remoteHost: remoteHost,
                remotePort: Int32(remotePort)
            )
        )
    }

    func setTunnelEnabled(ruleId: String, enabled: Bool) async throws -> PortForwardTunnelItem {
        LiveRustTypeMappers.toTunnelItem(
            try await inner.setTunnelEnabled(ruleId: ruleId, enabled: enabled)
        )
    }

    func removeTunnel(ruleId: String) async throws -> Bool {
        try await inner.removeTunnel(ruleId: ruleId)
    }

    func closeClient() async {
        await inner.closeClient()
    }
}

// MARK: - 真实 Rust `MobileCoreRuntime` 后端实现

final class MasterKeyProviderBridge: MobileMasterKeyProvider {
    private let storage: any MasterKeyStorageProtocol

    init(storage: any MasterKeyStorageProtocol) {
        self.storage = storage
    }

    func loadMasterKey() -> Data? { storage.loadMasterKey() }
    func storeMasterKey(key: Data) { storage.storeMasterKey(key) }
    func deleteMasterKey() { storage.deleteMasterKey() }
}

/// 真实连接 `nndesk-mobile-core` Rust 静态库 / `.xcframework` 的生产后端。
public final class LiveRustMobileBackend: MobileBackendProtocol, @unchecked Sendable {
    private let runtime: MobileCoreRuntime
    private let prefsFileURL: URL
    private let lock = NSLock()
    private var reduceMotionFlag: Bool

    /// 在后台线程初始化 `MobileCoreRuntime`，显式绑定 `clientOs = "ios"`。
    public init(
        filesDir: String,
        cacheDir: String,
        deviceName: String = "nnDesk iOS",
        masterKeyStorage: any MasterKeyStorageProtocol
    ) throws {
        try FileManager.default.createDirectory(atPath: filesDir, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(atPath: cacheDir, withIntermediateDirectories: true)

        let config = MobileRuntimeConfig(
            filesDir: filesDir,
            cacheDir: cacheDir,
            deviceName: deviceName,
            clientOs: "ios"
        )
        let keyBridge = MasterKeyProviderBridge(storage: masterKeyStorage)
        self.runtime = try MobileCoreRuntime.create(config: config, keyProvider: keyBridge)
        self.prefsFileURL = URL(fileURLWithPath: filesDir).appendingPathComponent("ios_ui_prefs.json")
        self.reduceMotionFlag = Self.readReduceMotion(from: self.prefsFileURL)
    }

    /// 返回底层 Rust 运行时实际上报的操作系统标识（供集成测试核验 `"ios"`）。
    public func clientOs() -> String {
        runtime.clientOs()
    }

    public func localEndpointId() -> String { runtime.localEndpointId() }
    public func cacheDirPath() -> String { runtime.cacheDirPath() }
    public func notifyNetworkChanged() { runtime.notifyNetworkChanged() }

    public func listDevices() throws -> [DeviceItem] {
        try runtime.listDevices().map(LiveRustTypeMappers.toDeviceItem)
    }

    public func parseAssistInput(_ rawText: String) -> ParsedAssistTicket {
        LiveRustTypeMappers.toParsedAssist(runtime.parseAssistInput(rawText: rawText))
    }

    public func listRecentPeers() -> [RecentPeerItem] {
        runtime.listRecentPeers().map(LiveRustTypeMappers.toRecentPeer)
    }

    public func saveRecentPeer(
        endpointId: String,
        displayName: String,
        ticketOrId: String,
        os: DeviceOsKind,
        starred: Bool?
    ) throws -> [RecentPeerItem] {
        try runtime.saveRecentPeer(
            endpointId: endpointId,
            displayName: displayName,
            ticketOrId: ticketOrId,
            os: LiveRustTypeMappers.fromDeviceOs(os),
            starred: starred
        ).map(LiveRustTypeMappers.toRecentPeer)
    }

    public func removeRecentPeer(endpointId: String) throws -> [RecentPeerItem] {
        try runtime.removeRecentPeer(endpointId: endpointId).map(LiveRustTypeMappers.toRecentPeer)
    }

    public func clearRecentPeers() throws {
        try runtime.clearRecentPeers()
    }

    public func renameDevice(deviceId: String, newName: String) async throws -> DeviceItem {
        LiveRustTypeMappers.toDeviceItem(try await runtime.renameDevice(deviceId: deviceId, newName: newName))
    }

    public func setDeviceFavorite(deviceId: String, favorite: Bool) async throws -> DeviceItem {
        LiveRustTypeMappers.toDeviceItem(try await runtime.setDeviceFavorite(deviceId: deviceId, favorite: favorite))
    }

    public func configureDeviceWol(deviceId: String, macAddress: String?, broadcastAddr: String?, port: Int?) async throws -> DeviceItem {
        LiveRustTypeMappers.toDeviceItem(
            try await runtime.configureDeviceWol(
                deviceId: deviceId,
                macAddress: macAddress,
                broadcastAddr: broadcastAddr,
                port: port.map(Int32.init)
            )
        )
    }

    public func wakeDevice(deviceId: String) async throws {
        try await runtime.wakeDevice(deviceId: deviceId)
    }

    public func deleteDevice(deviceId: String) async throws -> Bool {
        try await runtime.deleteDevice(deviceId: deviceId)
    }

    public func probeServer(serverUrl: String) async throws -> ServerProbeSnapshot {
        LiveRustTypeMappers.toServerProbe(try await runtime.probeServer(serverUrl: serverUrl))
    }

    public func loginAccount(serverUrl: String, username: String, password: String) async throws -> AccountSnapshot {
        LiveRustTypeMappers.toAccountSnapshot(
            try await runtime.loginAccount(serverUrl: serverUrl, username: username, password: password)
        )
    }

    public func registerAccount(serverUrl: String, username: String, password: String, inviteCode: String?) async throws -> AccountSnapshot {
        LiveRustTypeMappers.toAccountSnapshot(
            try await runtime.registerAccount(
                serverUrl: serverUrl,
                username: username,
                password: password,
                inviteCode: inviteCode
            )
        )
    }

    public func logoutAccount() async throws {
        try await runtime.logoutAccount()
    }

    public func syncAccountDevices() async throws -> [DeviceItem] {
        try await runtime.syncAccountDevices().map(LiveRustTypeMappers.toDeviceItem)
    }

    public func accountSnapshot() -> AccountSnapshot {
        LiveRustTypeMappers.toAccountSnapshot(runtime.accountSnapshot())
    }

    public func loadSettings() -> AppPreferences {
        lock.lock()
        let rm = reduceMotionFlag
        lock.unlock()
        return LiveRustTypeMappers.toAppPreferences(runtime.loadSettings(), reduceMotion: rm)
    }

    public func saveSettings(_ settings: AppPreferences) throws -> AppPreferences {
        lock.lock()
        reduceMotionFlag = settings.reduceMotion
        Self.writeReduceMotion(settings.reduceMotion, to: prefsFileURL)
        lock.unlock()
        let saved = try runtime.saveSettings(settings: LiveRustTypeMappers.fromAppPreferences(settings))
        return LiveRustTypeMappers.toAppPreferences(saved, reduceMotion: settings.reduceMotion)
    }

    public func exportDiagnosticLogs() -> String { runtime.exportDiagnosticLogs() }

    public func connectSession(request: SessionConnectRequest, callbacks: RemoteSessionCallbacks) async throws -> any RemoteSessionClientProtocol {
        let listener = RustSessionListenerBridge(callbacks: callbacks)
        let session = try await runtime.connectSession(
            req: LiveRustTypeMappers.fromConnectRequest(request),
            listener: listener
        )
        return LiveRustRemoteSessionAdapter(inner: session, onEncodedFrame: callbacks.onEncodedVideoFrame)
    }

    public func disconnectAllSessions(reason: String) async {
        await runtime.disconnectAllSessions(reason: reason)
    }

    public func listRemoteApps(target: ToolLaunchTarget) async throws -> [RemoteAppItem] {
        try await runtime.listRemoteApps(target: LiveRustTypeMappers.fromToolTarget(target))
            .map(LiveRustTypeMappers.toRemoteAppItem)
    }

    public func listRemoteAppsV2(target: ToolLaunchTarget) async throws -> [RemoteAppItem] {
        try await runtime.listRemoteAppsV2(target: LiveRustTypeMappers.fromToolTarget(target))
            .map(LiveRustTypeMappers.toRemoteAppItem)
    }

    public func filterRemoteApps(_ apps: [RemoteAppItem], query: String) -> [RemoteAppItem] {
        RemoteAppSearchFilter.filter(apps, query: query)
    }

    public func launchRemoteApp(target: ToolLaunchTarget, app: RemoteAppItem) async throws {
        try await runtime.launchRemoteApp(
            target: LiveRustTypeMappers.fromToolTarget(target),
            app: LiveRustTypeMappers.fromRemoteAppItem(app)
        )
    }

    public func diagnoseSessionLink(sessionHandle: Int64) async throws -> LinkDiagnosisSnapshot {
        LiveRustTypeMappers.toLinkDiagnosis(try await runtime.diagnoseSessionLink(sessionHandle: sessionHandle))
    }

    public func diagnoseDeviceLink(target: ToolLaunchTarget) async throws -> LinkDiagnosisSnapshot {
        LiveRustTypeMappers.toLinkDiagnosis(
            try await runtime.diagnoseDeviceLink(target: LiveRustTypeMappers.fromToolTarget(target))
        )
    }

    public func diagnoseLocalLink() async throws -> LinkDiagnosisSnapshot {
        LiveRustTypeMappers.toLinkDiagnosis(try await runtime.diagnoseLocalLink())
    }

    public func checkLocalTcpPort(_ preferredPort: Int) -> LocalPortCheckResult {
        LiveRustTypeMappers.toLocalPortCheck(runtime.checkLocalTcpPort(preferredPort: Int32(preferredPort)))
    }

    public func openFileTransferClient(
        target: ToolLaunchTarget,
        onUpdated: @escaping @Sendable ([FileTransferTaskItem]) -> Void
    ) async throws -> any FileTransferClientProtocol {
        let listener = RustTransferListenerBridge(onUpdated: onUpdated)
        let client = try await runtime.openFileTransferClient(
            target: LiveRustTypeMappers.fromToolTarget(target),
            listener: listener
        )
        return LiveRustFileTransferAdapter(inner: client)
    }

    public func openPortForwardClient(
        target: ToolLaunchTarget,
        onUpdated: @escaping @Sendable ([PortForwardTunnelItem]) -> Void
    ) async throws -> any PortForwardClientProtocol {
        let listener = RustPortForwardListenerBridge(onUpdated: onUpdated)
        let client = try await runtime.openPortForwardClient(
            target: LiveRustTypeMappers.fromToolTarget(target),
            listener: listener
        )
        return LiveRustPortForwardAdapter(inner: client)
    }

    private static func readReduceMotion(from url: URL) -> Bool {
        guard let data = try? Data(contentsOf: url),
              let dict = try? JSONDecoder().decode([String: Bool].self, from: data)
        else { return false }
        return dict["reduceMotion"] ?? false
    }

    private static func writeReduceMotion(_ value: Bool, to url: URL) {
        if let data = try? JSONEncoder().encode(["reduceMotion": value]) {
            try? data.write(to: url, options: .atomic)
        }
    }
}
