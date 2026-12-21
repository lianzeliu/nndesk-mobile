// @author kongweiguang

import Foundation
import Observation

/// 横屏沉浸式远程桌面会话核心状态容器（`@Observable @MainActor`）：
/// 统筹零延迟本地光标、视口缩放与四边推屏避让、8 态手势仲裁、零双发 IME、粘滞键/物理键防卡死以及音视频硬件引擎三态生命周期。
@Observable
@MainActor
public final class RemoteSessionStore {
    public internal(set) var snapshot: SessionSnapshot = SessionSnapshot()
    public internal(set) var cursor: CursorSnapshot = CursorSnapshot()
    public internal(set) var localCursorNormalized: NormalizedPoint = NormalizedPoint(x: 0.5, y: 0.5)
    public internal(set) var viewport: SessionViewportState = SessionViewportState()

    public internal(set) var keyboardMode: SessionKeyboardMode = .hidden
    public internal(set) var pcKeyboardPage: PcKeyboardPage = .main
    public internal(set) var capsLockOn: Bool = false
    public internal(set) var stickyModifiers: StickyModifierSnapshot = StickyModifierSnapshot()
    public internal(set) var imeMarkedText: String?

    public internal(set) var virtualMouseVisible: Bool = false
    public internal(set) var virtualMouseDragLocked: Bool = false
    public var hudVisible: Bool = false
    public var activeDrawer: SessionToolDrawer = .none {
        didSet {
            if activeDrawer != .none {
                brakeActiveMomentum()
            }
        }
    }
    public var floatingBallOnRightEdge: Bool = true
    public var floatingBallVerticalRatio: Double = 0.42
    public internal(set) var floatingBallIdle: Bool = false
    public var maxScreenFps: Int32 = 120
    /// 会话是否处于最小化回主控台状态（最小化期间退/回前台不误拉起后台视频硬解）。
    public internal(set) var isMinimized: Bool = false
    /// 会话是否已因真正进入 `.background` 执行了硬解解绑与音频暂停（用于区分 `.inactive -> .active` 与 `.background -> .active`）。
    public internal(set) var isSuspendedForBackground: Bool = false
    /// 被控端键鼠注入遭遇 Windows UIPI / 高权限窗口拦截时的可操作提醒标记。
    public internal(set) var inputElevationRequired: Bool = false
    /// 是否正在等待被控端确认系统服务提权（防重复点击请求）。
    public internal(set) var inputElevationInFlight: Bool = false
    /// 被控端高权限系统服务已就绪并触发平滑移交重连过渡标记。
    public internal(set) var serviceTakeoverReconnecting: Bool = false
    /// 最近一次从远端电脑同步到达的剪贴板文本。
    public internal(set) var lastRemoteClipboardText: String?
    /// 最近一次针对当前远控会话执行的 1.5s 无感白话链路诊断报告。
    public internal(set) var linkDiagnosis: LinkDiagnosisSnapshot?
    /// 会话链路诊断是否正在执行中（防止重复并发探测）。
    public internal(set) var isDiagnosingLink: Bool = false
    /// 会话链路诊断最近一次失败说明。
    public internal(set) var linkDiagnosisError: String?
    /// 串行化单窗自适应、远端字号缩放与窗口还原指令的 FIFO 尾链任务（防止连续快点 `A+` / `100%` 在异步 FFI 挂起期间乱序到达）。
    @ObservationIgnored var lastWindowFitControlTask: Task<Void, Never>?
    /// 手机旋转或分屏容器净尺寸变化触发单窗自适应重同步的 `120ms` 防抖任务。
    @ObservationIgnored var windowFitResizeDebounceTask: Task<Void, Never>?
    /// 最近一次已向被控端同步成功的单窗自适应净画布尺寸（pt），用于过滤软键盘开合与微抖动重复发包。
    @ObservationIgnored public internal(set) var lastSyncedWindowFitSizePt: (width: Int32, height: Int32)?

    @ObservationIgnored public let videoRenderer: any VideoRendererEngineProtocol
    @ObservationIgnored public let audioEngine: any AudioSessionEngineProtocol

    @ObservationIgnored var onToast: ((String, ToastStyle) -> Void)?
    /// 远端电脑推送剪贴板文本时的写入协调回调（写入系统粘贴板不触发 iOS 粘贴隐私横幅）。
    @ObservationIgnored public var onRemoteClipboardReceived: ((String) -> Void)?
    @ObservationIgnored var backend: (any MobileBackendProtocol)?
    @ObservationIgnored var client: (any RemoteSessionClientProtocol)?
    @ObservationIgnored private var credentialFailure: (@MainActor @Sendable (any Error) -> Void)?
    @ObservationIgnored var lastConnectRequest: SessionConnectRequest?
    /// 单调递增的连接代次守卫：防止建连握手或断线重连期间用户点击「取消」或切换设备后迟到结果劫持会话状态与音频。
    @ObservationIgnored var connectGeneration: UInt64 = 0
    /// 提权请求等待远端 `SystemControlAck` 回执的超时自动复位任务（防按钮永久卡在「等待确认…」）。
    @ObservationIgnored var inputElevationTimeoutTask: Task<Void, Never>?
    /// 提权请求未收到回执时的自动复位超时时长（默认 30 秒，供单元测试注入短超时）。
    @ObservationIgnored var inputElevationTimeoutDuration: Duration = .seconds(30)
    /// 按视图实例 `UUID` 注册的外接物理键盘已按下键排空回调（失焦/开抽屉/切观看模式/退后台同步触发）。
    @ObservationIgnored var hardwareKeyReleaseHooks: [UUID: @MainActor () -> Void] = [:]
    /// 按视图实例 `UUID` 注册的 `CADisplayLink` 惯性滚屏急停钩子（转屏/弹内置键盘/开抽屉/切模式同步刹停）。
    @ObservationIgnored var momentumBrakeHooks: [UUID: @MainActor () -> Void] = [:]

    @ObservationIgnored var gestureMachine = PointerGestureMachine()
    @ObservationIgnored var stickyMachine = StickyModifierMachine()
    @ObservationIgnored var imeArbiter = ImeInputArbiter()

    public var activeSessionHandle: Int64? {
        client?.nativeHandle()
    }

    public init(
        backend: (any MobileBackendProtocol)?,
        videoRenderer: any VideoRendererEngineProtocol = NoopVideoRendererEngine(),
        audioEngine: any AudioSessionEngineProtocol = NoopAudioSessionEngine()
    ) {
        self.backend = backend
        self.videoRenderer = videoRenderer
        self.audioEngine = audioEngine
    }

    public func bindBackend(_ backend: any MobileBackendProtocol) {
        self.backend = backend
    }

    /// 绑定视图实例级物理键盘按键排空钩子（由 `TouchGestureOverlay` 按自身 `instanceToken` 注册）。
    public func bindHardwareKeyReleaseHook(token: UUID, handler: @escaping @MainActor () -> Void) {
        hardwareKeyReleaseHooks[token] = handler
    }

    /// 解绑视图实例级物理键盘按键排空钩子（`dismantleUIView` 仅移除自身令牌）。
    public func unbindHardwareKeyReleaseHook(token: UUID) {
        hardwareKeyReleaseHooks.removeValue(forKey: token)
        momentumBrakeHooks.removeValue(forKey: token)
    }

    /// 绑定视图实例级惯性滚屏急停钩子（转屏、打开抽屉、弹出键盘或切换模式时立即销毁 `CADisplayLink`）。
    public func bindMomentumBrakeHook(token: UUID, handler: @escaping @MainActor () -> Void) {
        momentumBrakeHooks[token] = handler
    }

    /// 立即刹停所有活跃惯性滚屏（不误释放仍在按住的外接物理按键）。
    public func brakeActiveMomentum() {
        gestureMachine.stopMomentum()
        for hook in momentumBrakeHooks.values {
            hook()
        }
    }

    // MARK: - 会话建连、重连、前后台三态分级自愈与优雅退出

    public func connect(_ req: SessionConnectRequest, onConnectionFailure: (@MainActor @Sendable (any Error) -> Void)? = nil) async -> Bool {
        guard let backend else {
            snapshot.phase = .failed
            snapshot.lastError = "核心引擎尚未就绪"
            return false
        }

        if client != nil {
            await disconnect(reason: "switch_session")
        }

        connectGeneration &+= 1
        let activeGeneration = connectGeneration
        resetCursorForNewGeneration()
        cancelInputElevationTimeout()
        isMinimized = false
        isSuspendedForBackground = false
        inputElevationRequired = false
        inputElevationInFlight = false
        serviceTakeoverReconnecting = false
        linkDiagnosis = nil
        isDiagnosingLink = false
        linkDiagnosisError = nil
        lastWindowFitControlTask?.cancel()
        lastWindowFitControlTask = nil
        windowFitResizeDebounceTask?.cancel()
        windowFitResizeDebounceTask = nil
        lastSyncedWindowFitSizePt = nil
        credentialFailure = onConnectionFailure
        lastConnectRequest = req
        videoRenderer.reset()
        snapshot = SessionSnapshot(
            phase: .connecting,
            targetEndpoint: req.ticketOrEndpoint,
            remoteHostName: req.deviceName,
            interactionMode: req.initialInteractionMode,
            qualityPreset: req.qualityPreset,
            targetFps: req.targetFps,
            localAudioMuted: !req.audioEnabled
        )

        let rendererRef = videoRenderer
        let callbacks = RemoteSessionCallbacks(
            onSnapshotChanged: { [weak self] nextSnap in
                Task { @MainActor [weak self] in
                    guard let self, self.connectGeneration == activeGeneration else { return }
                    if nextSnap.phase == .failed, let reason = nextSnap.lastError {
                        onConnectionFailure?(DeviceHandshakeFailure(reason: reason))
                    }
                    self.applyIncomingSnapshot(nextSnap)
                }
            },
            onVideoSizeChanged: { [weak self] _, w, h in
                Task { @MainActor [weak self] in
                    guard let self, self.connectGeneration == activeGeneration else { return }
                    self.updateVideoDimensions(width: w, height: h)
                }
            },
            onCursorUpdated: { [weak self] nextCursor in
                Task { @MainActor [weak self] in
                    guard let self, self.connectGeneration == activeGeneration else { return }
                    self.cursor = nextCursor
                }
            },
            onRemoteClipboardText: { [weak self] text in
                Task { @MainActor [weak self] in
                    guard let self, self.connectGeneration == activeGeneration else { return }
                    self.handleIncomingRemoteClipboardText(text)
                }
            },
            onSystemControlAck: { [weak self] action, accepted, detail in
                Task { @MainActor [weak self] in
                    guard let self, self.connectGeneration == activeGeneration else { return }
                    self.handleSystemControlAck(action: action, accepted: accepted, detail: detail)
                }
            },
            onSessionError: { [weak self] message in
                Task { @MainActor [weak self] in
                    guard let self, self.connectGeneration == activeGeneration else { return }
                    onConnectionFailure?(DeviceHandshakeFailure(reason: message))
                    self.snapshot.lastError = message
                    self.onToast?(message, .warning)
                }
            },
            onEncodedVideoFrame: { frame in
                // 铁律：直接在后台线程非阻塞送入硬解器专属高优串行队列，零 MainActor 跳转延迟！
                rendererRef.enqueueEncodedFrame(frame)
            }
        )

        do {
            let connectedClient = try await backend.connectSession(request: req, callbacks: callbacks)
            // 校验代次：若在握手期间用户已点击「取消连接」或切换了目标设备，立刻销毁幽灵连接，绝不覆写状态或出声！
            guard connectGeneration == activeGeneration else {
                connectedClient.detachVideoSink()
                try? await connectedClient.disconnect(reason: "cancelled_during_connect")
                return false
            }
            self.client = connectedClient
            let initial = connectedClient.snapshot()
            applyIncomingSnapshot(initial)
            if initial.phase == .failed || initial.phase == .closed {
                if let reason = initial.lastError { onConnectionFailure?(DeviceHandshakeFailure(reason: reason)) }
                return false
            }
            videoRenderer.setKeyframeRequestHandler { [weak self] in
                Task { @MainActor [weak self] in
                    guard let self,
                          self.connectGeneration == activeGeneration,
                          let activeClient = self.client,
                          !self.isMinimized,
                          !self.isSuspendedForBackground
                    else { return }
                    try? await activeClient.requestIdr()
                }
            }
            // 双保险闭环：硬解器重建 `CMVideoFormatDescription` 时从 SPS/VPS 提取真实像素尺寸并立即同步视口，根除切屏/虚拟屏四重黑边与触控偏移。
            videoRenderer.setDecodedDimensionsChangeHandler { [weak self] w, h in
                Task { @MainActor [weak self] in
                    guard let self, self.connectGeneration == activeGeneration else { return }
                    if self.snapshot.videoWidth != w
                        || self.snapshot.videoHeight != h
                        || self.viewport.videoWidth != w
                        || self.viewport.videoHeight != h
                    {
                        self.updateVideoDimensions(width: w, height: h)
                    }
                }
            }
            videoRenderer.setRenderedFrameHandler { [weak self] displayId, frameSeq, connectionGeneration in
                Task { @MainActor [weak self] in
                    guard let self,
                          self.connectGeneration == activeGeneration,
                          let activeClient = self.client
                    else { return }
                    activeClient.notifyVideoFrameRendered(
                        displayId: displayId,
                        frameSeq: frameSeq,
                        connectionGeneration: connectionGeneration
                    )
                }
            }
            connectedClient.attachVideoSink()
            audioEngine.startSessionAudio(
                sessionMediaHandle: connectedClient.sessionMediaHandle(),
                playbackMuted: !req.audioEnabled
            )
            return true
        } catch {
            guard connectGeneration == activeGeneration else {
                return false
            }
            onConnectionFailure?(error)
            let reason = LiveRustTypeMappers.describeError(error)
            snapshot.phase = .failed
            snapshot.lastError = reason
            return false
        }
    }

    /// 重新连接当前远控会话（终态自动走完整新建链，非终态带 `connectGeneration` 守卫原地重连）。
    public func reconnect() async {
        resetCursorForNewGeneration()
        if client == nil || snapshot.phase == .failed || snapshot.phase == .closed {
            teardownDeadClient()
            await reconnectFreshFromLastRequest()
            return
        }
        guard let activeClient = client else { return }
        let expectedGeneration = connectGeneration
        releaseAllModifiersAndLocks()
        do {
            let next = try await activeClient.reconnect()
            guard connectGeneration == expectedGeneration else { return }
            if next.phase == .failed || next.phase == .closed {
                if let reason = next.lastError { credentialFailure?(DeviceHandshakeFailure(reason: reason)) }
                teardownDeadClient()
                await reconnectFreshFromLastRequest()
                return
            }
            applyIncomingSnapshot(next)
            if !isMinimized && !isSuspendedForBackground {
                activeClient.attachVideoSink()
            }
        } catch {
            guard connectGeneration == expectedGeneration else { return }
            credentialFailure?(error)
            if snapshot.phase == .failed || snapshot.phase == .closed {
                teardownDeadClient()
            }
            onToast?("重连失败：\(LiveRustTypeMappers.describeError(error))", .error)
        }
    }

    /// 清除上一代形状与可见性；本地坐标和 View 持有的直接触点涟漪均保留。
    private func resetCursorForNewGeneration() {
        cursor = CursorSnapshot(visible: false)
    }

    public func disconnect(reason: String = "user_exit") async {
        credentialFailure = nil
        connectGeneration &+= 1
        cancelInputElevationTimeout()
        isMinimized = false
        isSuspendedForBackground = false
        inputElevationRequired = false
        inputElevationInFlight = false
        serviceTakeoverReconnecting = false
        linkDiagnosis = nil
        isDiagnosingLink = false
        linkDiagnosisError = nil
        lastWindowFitControlTask?.cancel()
        lastWindowFitControlTask = nil
        windowFitResizeDebounceTask?.cancel()
        windowFitResizeDebounceTask = nil
        lastSyncedWindowFitSizePt = nil
        releaseAllModifiersAndLocks()
        keyboardMode = .hidden
        activeDrawer = .none
        virtualMouseVisible = false

        let oldClient = client
        client = nil
        videoRenderer.setKeyframeRequestHandler(nil)
        videoRenderer.setDecodedDimensionsChangeHandler(nil)
        videoRenderer.setRenderedFrameHandler(nil)
        oldClient?.detachVideoSink()
        audioEngine.stopSessionAudio()
        videoRenderer.reset()

        if let oldClient {
            try? await oldClient.disconnect(reason: reason)
        }
        snapshot.lastError = nil
        snapshot.phase = .closed
    }

    private func handleIncomingRemoteClipboardText(_ text: String) {
        guard !text.isEmpty, snapshot.phase.isActiveOrConnecting, snapshot.capabilities.supportsClipboard else { return }
        lastRemoteClipboardText = text
        onRemoteClipboardReceived?(text)
    }

    /// 构造复用当前活跃会话句柄的专业工具连接目标。
    public func currentToolTarget() -> ToolLaunchTarget? {
        guard let req = lastConnectRequest else { return nil }
        return ToolLaunchTarget(
            activeSessionHandle: client?.nativeHandle(),
            ticketOrEndpoint: snapshot.targetEndpoint.isEmpty ? req.ticketOrEndpoint : snapshot.targetEndpoint,
            deviceId: req.deviceId,
            deviceName: snapshot.remoteHostName.isEmpty ? req.deviceName : snapshot.remoteHostName,
            deviceOs: snapshot.remoteOs,
            directAddrs: req.directAddrs,
            relayUrl: req.relayUrl,
            authKind: req.authKind,
            credential: req.credential
        )
    }

    func applyIncomingSnapshot(_ next: SessionSnapshot) {
        let previousPhase = snapshot.phase
        let sizeChanged = next.videoWidth != snapshot.videoWidth || next.videoHeight != snapshot.videoHeight
        var sanitized = next
        if !sanitized.grantedFullControl && sanitized.interactionMode != .viewOnly {
            sanitized.interactionMode = .viewOnly
        }
        snapshot = sanitized
        if sanitized.phase == .closed || sanitized.phase == .failed {
            releaseAllModifiersAndLocks()
            keyboardMode = .hidden
            activeDrawer = .none
            virtualMouseVisible = false
            isMinimized = false
            isSuspendedForBackground = false
            cancelInputElevationTimeout()
            windowFitResizeDebounceTask?.cancel()
            windowFitResizeDebounceTask = nil
            lastSyncedWindowFitSizePt = nil
            inputElevationRequired = false
            inputElevationInFlight = false
            serviceTakeoverReconnecting = false
            teardownDeadClient()
        } else {
            if sanitized.phase == .streaming {
                serviceTakeoverReconnecting = false
                if previousPhase == .reconnecting, !isMinimized, !isSuspendedForBackground {
                    _ = videoRenderer.prepareForForegroundResume()
                    client?.attachVideoSink()
                }
            }
            if !sanitized.grantedFullControl {
                releaseAllModifiersAndLocks()
                keyboardMode = .hidden
            }
        }
        if sizeChanged && sanitized.videoWidth > 0 && sanitized.videoHeight > 0 {
            updateVideoDimensions(width: sanitized.videoWidth, height: sanitized.videoHeight)
        }
    }

    func cancelInputElevationTimeout() {
        inputElevationTimeoutTask?.cancel()
        inputElevationTimeoutTask = nil
    }

    private func teardownDeadClient() {
        let deadClient = client
        client = nil
        videoRenderer.setKeyframeRequestHandler(nil)
        videoRenderer.setDecodedDimensionsChangeHandler(nil)
        videoRenderer.setRenderedFrameHandler(nil)
        deadClient?.detachVideoSink()
        audioEngine.stopSessionAudio()
        videoRenderer.reset()
    }

    private func reconnectFreshFromLastRequest() async {
        guard let req = lastConnectRequest else { return }
        let ok = await connect(req, onConnectionFailure: credentialFailure)
        if !ok {
            onToast?("重连失败：\(snapshot.lastError ?? "建立远程连接失败")", .error)
        }
    }
}
