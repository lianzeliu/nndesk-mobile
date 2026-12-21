// @author kongweiguang

import Foundation
import Observation

/// 默认跨平台文件流导入导出桥（Linux / 离线单测兜底实现，iOS 生产环境由 `SecurityScopedFileStreamer` 注入覆盖）。
public struct DefaultLocalFileStreamBridge: FileImportExportBridgeProtocol {
    public static let chunkBytes = 64 * 1024

    public init() {}

    /// 采用固定 64KiB 缓冲区将源文件流式拷贝至暂存目录，避免一次性加载大文件撑爆内存。
    public func stageSecurityScopedFileForUpload(sourceURL: URL, stagingDir: URL) throws -> (stagedPath: String, displayName: String) {
        try FileManager.default.createDirectory(at: stagingDir, withIntermediateDirectories: true)
        let originalName = sourceURL.lastPathComponent.isEmpty ? "upload.bin" : sourceURL.lastPathComponent
        let destURL = stagingDir.appendingPathComponent("\(UUID().uuidString.prefix(8))_\(originalName)")

        _ = FileManager.default.createFile(atPath: destURL.path, contents: nil)
        let reader = try FileHandle(forReadingFrom: sourceURL)
        defer { try? reader.close() }
        let writer = try FileHandle(forWritingTo: destURL)
        defer { try? writer.close() }

        var keepReading = true
        while keepReading {
            #if canImport(ObjectiveC)
            try autoreleasepool {
                let chunk = try reader.read(upToCount: Self.chunkBytes) ?? Data()
                if chunk.isEmpty {
                    keepReading = false
                } else {
                    try writer.write(contentsOf: chunk)
                }
            }
            #else
            let chunk = try reader.read(upToCount: Self.chunkBytes) ?? Data()
            if chunk.isEmpty {
                keepReading = false
            } else {
                try writer.write(contentsOf: chunk)
            }
            #endif
        }
        return (destURL.path, originalName)
    }

    public func defaultDownloadsDirectory(fallbackCacheDir: URL) throws -> URL {
        let dir = fallbackCacheDir.appendingPathComponent("downloads", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    public func sweepExpiredUploadStagingFiles(stagingDir: URL, maxAgeSeconds: TimeInterval) {
        guard let urls = try? FileManager.default.contentsOfDirectory(
            at: stagingDir,
            includingPropertiesForKeys: [.contentModificationDateKey],
            options: [.skipsHiddenFiles]
        ) else { return }
        let cutoff = Date().addingTimeInterval(-maxAgeSeconds)
        for url in urls {
            if let values = try? url.resourceValues(forKeys: [.contentModificationDateKey]),
               let mtime = values.contentModificationDate,
               mtime < cutoff
            {
                try? FileManager.default.removeItem(at: url)
            }
        }
    }
}

/// 顶层应用依赖装配与全局路由容器（`@Observable @MainActor`）。
///
/// 架构红线：
/// - 共享内核 `MobileCoreRuntime` 严格在后台线程初始化，绝不阻塞首帧渲染；
/// - 若初始化失败，显式停留在 `.failed(message:)` 暴露错误横幅与 `retryBootstrap()` 重试入口，**绝不静默使用假后端兜底**！
@Observable
@MainActor
public final class AppContainer {
    public private(set) var bootstrapState: RuntimeBootstrapState
    public var activeRoute: NnDeskAppRoute = .console
    public private(set) var toast: ToastBannerMessage?

    public let consoleStore: ConsoleStore
    public let sessionStore: RemoteSessionStore
    public let fileTransferStore: FileTransferStore
    public let portForwardStore: PortForwardStore

    @ObservationIgnored private var backend: (any MobileBackendProtocol)?
    @ObservationIgnored private let backendFactory: (@Sendable () throws -> any MobileBackendProtocol)?
    @ObservationIgnored private let networkObserver: (any NetworkPathObserverProtocol)?
    @ObservationIgnored private var toastDismissTask: Task<Void, Never>?
    @ObservationIgnored private var isBootstrapping: Bool = false

    public var hasActiveSession: Bool {
        sessionStore.snapshot.phase.isActiveOrConnecting
    }

    /// 使用已就绪的后端实例直接初始化（供单测与 Live E2E 集成测试使用）。
    public init(
        backend: any MobileBackendProtocol,
        videoRenderer: any VideoRendererEngineProtocol = NoopVideoRendererEngine(),
        audioEngine: any AudioSessionEngineProtocol = NoopAudioSessionEngine(),
        fileStreamBridge: any FileImportExportBridgeProtocol = DefaultLocalFileStreamBridge(),
        networkObserver: (any NetworkPathObserverProtocol)? = nil
    ) {
        self.backend = backend
        self.backendFactory = nil
        self.networkObserver = networkObserver
        self.bootstrapState = .ready(localEndpointId: backend.localEndpointId())

        self.consoleStore = ConsoleStore(backend: backend)
        self.sessionStore = RemoteSessionStore(backend: backend, videoRenderer: videoRenderer, audioEngine: audioEngine)
        self.fileTransferStore = FileTransferStore(backend: backend, fileStreamBridge: fileStreamBridge)
        self.portForwardStore = PortForwardStore(backend: backend)

        wireStoreNotifications()
        startNetworkObservation(with: backend)
    }

    private init(
        backendFactory: @escaping @Sendable () throws -> any MobileBackendProtocol,
        videoRenderer: any VideoRendererEngineProtocol,
        audioEngine: any AudioSessionEngineProtocol,
        fileStreamBridge: any FileImportExportBridgeProtocol,
        networkObserver: (any NetworkPathObserverProtocol)?
    ) {
        self.backend = nil
        self.backendFactory = backendFactory
        self.networkObserver = networkObserver
        self.bootstrapState = .initializing

        self.consoleStore = ConsoleStore(backend: nil)
        self.sessionStore = RemoteSessionStore(backend: nil, videoRenderer: videoRenderer, audioEngine: audioEngine)
        self.fileTransferStore = FileTransferStore(backend: nil, fileStreamBridge: fileStreamBridge)
        self.portForwardStore = PortForwardStore(backend: nil)

        wireStoreNotifications()
    }

    /// 构造生产级默认容器：后台异步拉起真实 `LiveRustMobileBackend`（绑定 iOS Application Support 与 Caches 沙盒目录）。
    public static func makeDefault(
        masterKeyProvider: any MasterKeyStorageProtocol,
        videoRenderer: any VideoRendererEngineProtocol,
        audioEngine: any AudioSessionEngineProtocol,
        fileStreamBridge: (any FileImportExportBridgeProtocol)? = nil,
        networkObserver: (any NetworkPathObserverProtocol)? = nil,
        deviceName: String = "nnDesk iOS"
    ) -> AppContainer {
        let resolvedBridge = fileStreamBridge ?? DefaultLocalFileStreamBridge()
        let factory: @Sendable () throws -> any MobileBackendProtocol = {
            let fm = FileManager.default
            let appSupportBase = try fm.url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
                .appendingPathComponent("nnDesk", isDirectory: true)
            let cachesBase = try fm.url(for: .cachesDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
                .appendingPathComponent("nnDesk", isDirectory: true)
            return try LiveRustMobileBackend(filesDir: appSupportBase.path, cacheDir: cachesBase.path, deviceName: deviceName, masterKeyStorage: masterKeyProvider)
        }
        return AppContainer(backendFactory: factory, videoRenderer: videoRenderer, audioEngine: audioEngine, fileStreamBridge: resolvedBridge, networkObserver: networkObserver)
    }

    /// 在后台高优线程执行共享内核冷启动初始化，完成后自动装配各 Store 并清理超期暂存文件。
    public func bootstrap() async {
        if bootstrapState.isReady || isBootstrapping { return }
        guard let factory = backendFactory else { return }

        isBootstrapping = true
        bootstrapState = .initializing
        defer { isBootstrapping = false }

        do {
            let initializedBackend = try await Task.detached(priority: .userInitiated) {
                try factory()
            }.value

            self.backend = initializedBackend
            let ep = initializedBackend.localEndpointId()
            self.bootstrapState = .ready(localEndpointId: ep)

            consoleStore.bindBackend(initializedBackend)
            sessionStore.bindBackend(initializedBackend)
            fileTransferStore.bindBackend(initializedBackend)
            portForwardStore.bindBackend(initializedBackend)

            startNetworkObservation(with: initializedBackend)
            await consoleStore.refreshDevices()
            // Rust 后台任务可能在冷启动瞬间尚未完成历史登录态恢复，延迟复核一次确保已登录用户首屏自动同步。
            if !consoleStore.account.signedIn {
                Task { @MainActor [weak self] in
                    try? await Task.sleep(for: .milliseconds(350))
                    guard let self, let liveBackend = self.backend else { return }
                    let latestAccount = liveBackend.accountSnapshot()
                    if latestAccount.signedIn && !self.consoleStore.account.signedIn {
                        self.consoleStore.refreshAccountSnapshot()
                        await self.consoleStore.refreshDevices()
                    }
                }
            }
        } catch {
            let reason = LiveRustTypeMappers.describeError(error)
            self.bootstrapState = .failed(message: reason)
            showToast("核心引擎启动失败：\(reason)", style: .error)
        }
    }

    /// 供错误诊断横幅点击「重试初始化」调用。
    public func retryBootstrap() async {
        guard !isBootstrapping else { return }
        bootstrapState = .initializing
        await bootstrap()
    }

    // MARK: - 全局吐司与顶层导航动作

    public func showToast(_ text: String, style: ToastStyle = .info) {
        let msg = ToastBannerMessage(text: text, style: style)
        toast = msg
        toastDismissTask?.cancel()
        let msgId = msg.id
        // 与 StableToastBanner 规范对齐：错误态展示 4000ms，常规提示 2800ms。
        let durationMs = (style == .error) ? 4_000 : 2_800
        toastDismissTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(durationMs))
            if !Task.isCancelled, self?.toast?.id == msgId { self?.toast = nil }
        }
    }

    public func dismissToast() {
        toastDismissTask?.cancel()
        toast = nil
    }

    public func navigateBackToConsole() { activeRoute = .console }

    /// 路由只选择设备，目录的授权、重连与首次加载由详情页统一驱动。
    public func openDeviceDetail(deviceId: String) {
        activeRoute = .deviceDetail(deviceId: deviceId)
    }

    /// 判断指定设备是否已持有大小写无关匹配的活跃远控会话。
    public func hasReusableActiveSession(for device: DeviceItem) -> Bool {
        isMatchingActiveEndpoint(device.endpointId)
    }

    /// 从设备列表或详情页发起远程桌面会话（大小写无关复用活跃会话，并在以操控模式重进时恢复默认操控模式）。
    public func startDeviceSession(_ device: DeviceItem, viewOnly: Bool = false, credential: String = "") async {
        if hasReusableActiveSession(for: device) {
            if viewOnly {
                sessionStore.setInteractionMode(.viewOnly)
            } else if sessionStore.snapshot.interactionMode == .viewOnly && sessionStore.snapshot.grantedFullControl {
                sessionStore.setInteractionMode(consoleStore.settings.defaultInteractionMode)
            }
            activeRoute = .remoteSession
            sessionStore.resumeVideoAfterMinimize()
            return
        }
        if hasActiveSession {
            await closeAllToolStores()
        }
        let req = makeDeviceConnectRequest(for: device, viewOnly: viewOnly, credential: credential)
        activeRoute = .remoteSession
        let ok = await sessionStore.connect(req, onConnectionFailure: credentialFailure(for: device, submitted: credential))
        if !ok {
            showToast(sessionStore.snapshot.lastError ?? "建立远程连接失败", style: .error)
        }
    }

    /// 统一快速启动闭环：先确保建立或复用同一设备的远控会话（拿到 `activeSessionHandle`），再单连接启动远端应用并弹成功提示。
    public func launchQuickAppAndEnterSession(
        _ app: RemoteAppItem,
        on device: DeviceItem,
        credential: String = ""
    ) async {
        if hasReusableActiveSession(for: device) {
            if sessionStore.snapshot.interactionMode == .viewOnly && sessionStore.snapshot.grantedFullControl {
                sessionStore.setInteractionMode(consoleStore.settings.defaultInteractionMode)
            }
            activeRoute = .remoteSession
            sessionStore.resumeVideoAfterMinimize()
        } else {
            if hasActiveSession {
                await closeAllToolStores()
            }
            consoleStore.setQuickAppLaunching(deviceId: device.deviceId, appKey: app.stableKey)
            let req = makeDeviceConnectRequest(for: device, viewOnly: false, credential: credential)
            let ok = await sessionStore.connect(req, onConnectionFailure: credentialFailure(for: device, submitted: credential))
            if !ok {
                consoleStore.setQuickAppLaunching(deviceId: device.deviceId, appKey: nil)
                showToast(sessionStore.snapshot.lastError ?? "建立远程连接失败", style: .error)
                return
            }
            activeRoute = .remoteSession
        }

        let handle = sessionStore.activeSessionHandle
        let launched = await consoleStore.launchQuickApp(
            app,
            on: device,
            credential: credential,
            activeSessionHandle: handle
        )
        if launched {
            showToast("已为您在远端启动「\(app.name)」", style: .success)
        }
    }

    /// 向目标设备发送锁屏/重启/关机指令（若已有该设备活跃会话则复用当前控制流，否则走带凭据的轻量连接）。
    public func sendDevicePowerAction(
        device: DeviceItem,
        action: RemotePowerActionKind,
        credential: String = ""
    ) async -> Bool {
        if hasReusableActiveSession(for: device) {
            await sessionStore.sendPowerAction(action)
            return true
        }
        return await consoleStore.sendDevicePowerAction(device: device, action: action, credential: credential)
    }

    /// 从「远程协助」页按当前拆填票据与验证码发起会话。
    public func startAssistSession() async {
        guard let req = consoleStore.buildAssistConnectRequest(maxScreenFps: sessionStore.maxScreenFps) else {
            if let err = consoleStore.assistError {
                showToast(err, style: .warning)
            }
            return
        }
        consoleStore.setAssistConnecting(true)
        defer { consoleStore.setAssistConnecting(false) }

        activeRoute = .remoteSession
        let ok = await sessionStore.connect(req)
        if ok {
            consoleStore.recordRecentAssistConnection(from: req)
        } else {
            activeRoute = .console
            let reason = sessionStore.snapshot.lastError ?? "连接伙伴电脑失败"
            consoleStore.setAssistError(reason)
            showToast(reason, style: .error)
        }
    }

    /// 捕获原始设备与提交值，延迟回调只能撤销该目标当前仍在使用的凭据。
    private func credentialFailure(for device: DeviceItem, submitted: String) -> @MainActor @Sendable (any Error) -> Void {
        { [weak self] error in self?.consoleStore.deviceAuthorization.reject(error, submitted: submitted, for: device) }
    }

    public func returnToActiveSession() {
        guard hasActiveSession else { return }
        activeRoute = .remoteSession
        sessionStore.resumeVideoAfterMinimize()
    }

    public func minimizeSessionToConsole() {
        sessionStore.suspendVideoForMinimize()
        activeRoute = .console
    }

    public func exitActiveSession() async {
        sessionStore.activeDrawer = .none
        await closeAllToolStores()
        await sessionStore.disconnect(reason: "user_exit")
        activeRoute = .console
    }

    /// 从设备详情页免视频秒开独立全屏工具（若该设备已有活跃远控会话则自动复用连接句柄）。
    public func openStandaloneTool(_ kind: StandaloneToolKind, for device: DeviceItem, credential: String = "") async {
        let reuseHandle = reusableSessionHandle(for: device)
        let target = ToolLaunchTarget.fromDevice(device, activeSessionHandle: reuseHandle, credential: credential)
        let failed = credentialFailure(for: device, submitted: credential)
        activeRoute = .standaloneTool(kind: kind, target: target)
        switch kind {
        case .fileTransfer:
            await fileTransferStore.open(target: target, onConnectionFailure: failed)
        case .portForward:
            await portForwardStore.open(target: target, onConnectionFailure: failed)
        }
    }

    /// 在活跃远控会话内滑出右侧 `380pt` 文件/端口映射抽屉（目标会话未变且已连接时直接复用，绝不杀断在途传输或隧道）。
    public func openSessionDrawerTool(_ drawer: SessionToolDrawer) async {
        sessionStore.releaseAllModifiersAndLocks()
        sessionStore.activeDrawer = drawer
        guard let target = sessionStore.currentToolTarget() else { return }
        switch drawer {
        case .none, .controlCenter:
            break
        case .fileTransfer:
            guard !fileTransferStore.canReuseConnection(for: target) else { return }
            await fileTransferStore.open(target: target)
        case .portForward:
            guard !portForwardStore.canReuseConnection(for: target) else { return }
            await portForwardStore.open(target: target)
        }
    }

    public func closeSessionDrawer() {
        sessionStore.activeDrawer = .none
    }

    /// 统一响应三态 `AppScenePhase`：`.inactive` 保持画面不断流仅释放修饰键，`.background` 解绑硬解并暂停音频，`.active` 自愈恢复。
    public func handleScenePhase(_ phase: AppScenePhase) {
        sessionStore.handleScenePhase(phase)
    }

    public func handleScenePhaseChanged(isActive: Bool) {
        handleScenePhase(isActive ? .active : .background)
    }

    private func wireStoreNotifications() {
        consoleStore.onToast = { [weak self] text, style in
            self?.showToast(text, style: style)
        }
        sessionStore.onToast = { [weak self] text, style in
            self?.showToast(text, style: style)
        }
    }

    private func startNetworkObservation(with liveBackend: any MobileBackendProtocol) {
        networkObserver?.startObserving { [weak self] in
            liveBackend.notifyNetworkChanged()
            Task { @MainActor [weak self] in
                self?.sessionStore.releaseAllModifiersAndLocks()
            }
        }
    }

    private func isMatchingActiveEndpoint(_ endpointId: String) -> Bool {
        guard hasActiveSession else { return false }
        let lhs = sessionStore.snapshot.targetEndpoint.trimmingCharacters(in: .whitespacesAndNewlines)
        let rhs = endpointId.trimmingCharacters(in: .whitespacesAndNewlines)
        return !lhs.isEmpty && lhs.caseInsensitiveCompare(rhs) == .orderedSame
    }

    private func reusableSessionHandle(for device: DeviceItem) -> Int64? {
        hasReusableActiveSession(for: device) ? sessionStore.activeSessionHandle : nil
    }

    private func makeDeviceConnectRequest(
        for device: DeviceItem,
        viewOnly: Bool,
        credential: String
    ) -> SessionConnectRequest {
        let prefs = consoleStore.settings
        let resolvedAuth = ConnectionAuthKind.resolve(
            sameAccountTrusted: device.sameAccountTrusted,
            rawCredential: credential
        )
        return SessionConnectRequest(
            ticketOrEndpoint: device.endpointId,
            deviceId: device.deviceId,
            deviceName: device.name,
            directAddrs: device.lanAddresses,
            relayUrl: device.relayUrl,
            authKind: resolvedAuth.kind,
            credential: resolvedAuth.normalizedCredential,
            initialInteractionMode: viewOnly ? .viewOnly : prefs.defaultInteractionMode,
            qualityPreset: prefs.defaultQualityPreset,
            targetFps: Int32(prefs.defaultTargetFps),
            audioEnabled: prefs.audioEnabled,
            maxScreenFps: sessionStore.maxScreenFps
        )
    }

    private func closeAllToolStores() async {
        await fileTransferStore.close()
        await portForwardStore.close()
    }
}
