// @author kongweiguang

import Foundation
import NnDeskMobileCore

// MARK: - 文件传输 UniFFI 适配器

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
        LiveRustTypeMappers.toAppPreferences(runtime.loadSettings())
    }

    public func saveSettings(_ settings: AppPreferences) throws -> AppPreferences {
        let saved = try runtime.saveSettings(settings: LiveRustTypeMappers.fromAppPreferences(settings))
        return LiveRustTypeMappers.toAppPreferences(saved)
    }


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


}
