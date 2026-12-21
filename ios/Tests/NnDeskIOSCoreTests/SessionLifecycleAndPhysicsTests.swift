// @author kongweiguang

import Foundation
import XCTest
@testable import NnDeskIOSCore
@testable import NnDeskIOSMedia

final class SessionLifecycleAndPhysicsTests: XCTestCase {
    // MARK: - 1. 原本属于会话重连与代际守卫的回归测试

    /// 验证并发连接代际防幽灵会话：握手挂起期间主动断开或发起新连接时，旧会话返回后必须立即自销毁且不覆盖当前状态。
    @MainActor
    func testConnectGenerationCancelsStaleHandshakeAndPreventsGhostSession() async throws {
        let backend = MockMobileBackend()
        backend.connectSessionDelayMs = 80
        let store = RemoteSessionStore(backend: backend)

        let connectTask = Task {
            await store.connect(SessionConnectRequest(ticketOrEndpoint: "ep-slow-host"))
        }
        try await Task.sleep(for: .milliseconds(20))
        await store.disconnect(reason: "user_cancelled_during_handshake")
        let result = await connectTask.value

        XCTAssertFalse(result)
        XCTAssertEqual(store.snapshot.phase, .closed)
        XCTAssertNil(store.activeSessionHandle)
        let staleClient = try XCTUnwrap(backend.lastSessionClient)
        XCTAssertGreaterThanOrEqual(staleClient.disconnectCallCount, 1)
    }

    /// 验证终态 `.failed`（含 `client` 仍非空死句柄场景）调用 `reconnect()` 必须丢弃死句柄并重建新连接。
    @MainActor
    func testReconnectFromFailedStateWithNonNilDeadClientRebuildsSession() async throws {
        XCTAssertEqual(SampleBufferVideoRendererEngine.maxPendingQueueDepth, 2)

        let mockBackend = MockMobileBackend()
        let store = RemoteSessionStore(backend: mockBackend)
        let req = SessionConnectRequest(ticketOrEndpoint: "ep-lock-host", deviceName: "Win11-Workstation")

        let connected = await store.connect(req)
        XCTAssertTrue(connected)
        XCTAssertEqual(mockBackend.sessionConnectCallCount, 1)
        let deadClient = try XCTUnwrap(mockBackend.lastSessionClient)

        deadClient.simulateSystemControlAck(
            action: "InputElevationRequired",
            accepted: false,
            detail: "SendInput 被系统 UIPI 拦截"
        )
        try await Task.sleep(for: .milliseconds(25))
        XCTAssertTrue(store.inputElevationRequired)

        await store.requestInputElevation()
        XCTAssertEqual(deadClient.requestInputElevationCallCount, 1)
        XCTAssertTrue(store.inputElevationInFlight)

        deadClient.simulateSystemControlAck(
            action: "HostServiceTakeover",
            accepted: true,
            detail: "被控端系统服务已就绪"
        )
        try await Task.sleep(for: .milliseconds(25))
        XCTAssertTrue(store.serviceTakeoverReconnecting)
        XCTAssertFalse(store.inputElevationRequired)
        XCTAssertFalse(store.inputElevationInFlight)

        var failedSnap = deadClient.snapshot()
        failedSnap.phase = .failed
        failedSnap.lastError = "DXGI 采集受限 0x80070005：当前位于锁屏或安全桌面"
        deadClient.simulateRemoteSnapshot(failedSnap)
        try await Task.sleep(for: .milliseconds(25))

        XCTAssertEqual(store.snapshot.phase, .failed)
        XCTAssertTrue(store.snapshot.failurePresentation.isLockScreenOrAccessDenied)
        XCTAssertNil(store.activeSessionHandle)

        store.client = deadClient
        let reconnectCallsBefore = deadClient.reconnectCallCount
        await store.reconnect()

        XCTAssertEqual(deadClient.reconnectCallCount, reconnectCallsBefore)
        XCTAssertEqual(mockBackend.sessionConnectCallCount, 2)
        XCTAssertEqual(store.snapshot.phase, .streaming)
        XCTAssertNotNil(store.activeSessionHandle)
    }

    /// 验证 `reconnect()` 挂起期间用户调用 `disconnect()` 退出后，迟到返回绝不会复活幽灵会话；提权请求超时自动复位。
    @MainActor
    func testDisconnectDuringInFlightReconnectPreventsZombieSessionAndElevationAutoResets() async throws {
        let mockBackend = MockMobileBackend()
        let store = RemoteSessionStore(backend: mockBackend)
        store.inputElevationTimeoutDuration = .milliseconds(60)

        let connected = await store.connect(SessionConnectRequest(ticketOrEndpoint: "ep-reconnect-race"))
        XCTAssertTrue(connected)
        let activeClient = try XCTUnwrap(mockBackend.lastSessionClient)

        await store.requestInputElevation()
        XCTAssertTrue(store.inputElevationInFlight)
        try await Task.sleep(for: .milliseconds(100))
        XCTAssertFalse(store.inputElevationInFlight)

        activeClient.reconnectDelayMs = 80
        let reconnectTask = Task { await store.reconnect() }
        try await Task.sleep(for: .milliseconds(20))
        await store.disconnect(reason: "user_exit_mid_reconnect")
        await reconnectTask.value

        XCTAssertEqual(mockBackend.sessionConnectCallCount, 1)
        XCTAssertEqual(store.snapshot.phase, .closed)
        XCTAssertNil(store.activeSessionHandle)
        XCTAssertFalse(activeClient.videoSinkAttached)
    }

    // MARK: - 2. 硬解尺寸变更双保险、物理键盘跟踪/幽灵 keyUp 拦截与单例令牌测试

    /// 验证硬解器上报解码画面尺寸变更后，`RemoteSessionStore` 立即同步 `snapshot` 与 `viewport` 并重算 `fittedVideoRect`，
    /// 同时验证「单指滚屏」在收到内核 `.directTouch` 快照更新时不被覆盖。
    @MainActor
    func testDecodedDimensionsCallbackUpdatesViewportAndPreservesTouchScrollSubmode() async throws {
        let mockBackend = MockMobileBackend()
        let renderer = NoopVideoRendererEngine()
        let store = RemoteSessionStore(backend: mockBackend, videoRenderer: renderer)

        let ok = await store.connect(
            SessionConnectRequest(
                ticketOrEndpoint: "ep-adaptive",
                initialInteractionMode: .touchScroll
            )
        )
        XCTAssertTrue(ok)
        XCTAssertEqual(store.snapshot.interactionMode, .touchScroll)

        // 模拟内核遥测刷新快照：UniFFI 现已 1:1 原生承载 `.touchScroll`，且在 `.directTouch` 与 `.touchScroll` 间切换互不劫持
        let client = try XCTUnwrap(mockBackend.lastSessionClient)
        var wireSnap = client.snapshot()
        wireSnap.telemetry.rttMs = 14
        client.simulateRemoteSnapshot(wireSnap)
        try await Task.sleep(for: .milliseconds(25))
        XCTAssertEqual(store.snapshot.interactionMode, .touchScroll)
        store.setInteractionMode(.directTouch)
        XCTAssertEqual(store.snapshot.interactionMode, .directTouch)
        store.setInteractionMode(.touchScroll)
        XCTAssertEqual(store.snapshot.interactionMode, .touchScroll)

        // 模拟切入自适应虚拟屏 `1728x800`，硬解器从 SPS 捕获新尺寸回传主线程
        store.updateViewportGeometry(size: ViewportSize(width: 864, height: 400), bottomOccludedPts: 0)
        renderer.simulateDecodedDimensionsChange(width: 1728, height: 800)
        try await Task.sleep(for: .milliseconds(25))

        XCTAssertEqual(store.snapshot.videoWidth, 1728)
        XCTAssertEqual(store.snapshot.videoHeight, 800)
        XCTAssertEqual(store.viewport.videoWidth, 1728)
        XCTAssertEqual(store.viewport.videoHeight, 800)
        let fitted = SessionViewportMath.fittedVideoRect(
            container: store.viewport.containerSize,
            videoWidth: store.viewport.videoWidth,
            videoHeight: store.viewport.videoHeight
        )
        // 864:400 与 1728:800 长宽比完全一致，四边零黑边贴合
        XCTAssertEqual(fitted.x, 0.0, accuracy: 0.01)
        XCTAssertEqual(fitted.y, 0.0, accuracy: 0.01)
        XCTAssertEqual(fitted.width, 864.0, accuracy: 0.01)
        XCTAssertEqual(fitted.height, 400.0, accuracy: 0.01)
    }

    /// 验证 `HardwareKeyboardTracker`：① 普通键入集与失焦全量补发 `keyUp` + `releaseAllModifiers()`；
    /// ② `!isCanvasFirstResponderDesired` 下仅放行已跟踪配对 `keyUp`、彻底拦截幽灵 `keyUp`；③ 全局单例 `UUID` 令牌守卫。
    @MainActor
    func testHardwareKeyboardTrackerZeroStuckKeysGhostKeyUpBlockAndOwnerToken() async throws {
        let tokenA = UUID()
        let tokenB = UUID()
        var activeOwner: UUID?
        var trackerA = HardwareKeyboardTracker(ownerToken: tokenA)

        HardwareKeyboardTracker.claimOwnership(for: tokenA, activeOwnerToken: &activeOwner)
        XCTAssertEqual(activeOwner, tokenA)

        // 1. 画布聚焦时按下 'A'(0x04) 与 'W'(0x1A)：同步记入 pressedHidUsages
        let downA = trackerA.handleKeyChanged(
            rawHid: 0x04,
            pressed: true,
            modifiersMask: 0,
            isCanvasFirstResponderDesired: true,
            interactionMode: .mousePointer,
            activeOwnerToken: activeOwner
        )
        let downW = trackerA.handleKeyChanged(
            rawHid: 0x1A,
            pressed: true,
            modifiersMask: 0,
            isCanvasFirstResponderDesired: true,
            interactionMode: .mousePointer,
            activeOwnerToken: activeOwner
        )
        XCTAssertEqual(downA, .forward(hidUsage: 0x04, pressed: true, modifiersMask: 0, notifyExternalKeyboard: true))
        XCTAssertEqual(downW, .forward(hidUsage: 0x1A, pressed: true, modifiersMask: 0, notifyExternalKeyboard: true))
        XCTAssertEqual(trackerA.pressedHidUsages, [0x04, 0x1A])

        // 2. 切入 `systemIme`（`!isCanvasFirstResponderDesired`）：
        //    - 此前已按下的 'A'(0x04) 抬起时，允许配对补发一次 keyUp 并移出集合；
        //    - 在 `systemIme` 中新按下的 'B'(0x05)，其 keyDown 与随后的幽灵 keyUp 均被彻底拦截！
        let pairedUpA = trackerA.handleKeyChanged(
            rawHid: 0x04,
            pressed: false,
            modifiersMask: 2,
            isCanvasFirstResponderDesired: false,
            interactionMode: .mousePointer,
            activeOwnerToken: activeOwner
        )
        XCTAssertEqual(pairedUpA, .forward(hidUsage: 0x04, pressed: false, modifiersMask: 0, notifyExternalKeyboard: false))
        XCTAssertEqual(trackerA.pressedHidUsages, [0x1A])

        XCTAssertEqual(
            trackerA.handleKeyChanged(
                rawHid: 0x05,
                pressed: true,
                modifiersMask: 0,
                isCanvasFirstResponderDesired: false,
                interactionMode: .mousePointer,
                activeOwnerToken: activeOwner
            ),
            .ignore
        )
        XCTAssertEqual(
            trackerA.handleKeyChanged(
                rawHid: 0x05,
                pressed: false,
                modifiersMask: 0,
                isCanvasFirstResponderDesired: false,
                interactionMode: .mousePointer,
                activeOwnerToken: activeOwner
            ),
            .ignore
        )

        // 3. 绑定到 `RemoteSessionStore`：打开抽屉 / 切观看模式 / 进入 `.inactive` 时立即补发剩余 0x1A 的 keyUp + releaseAllModifiers()
        let mockBackend = MockMobileBackend()
        let store = RemoteSessionStore(backend: mockBackend)
        _ = await store.connect(SessionConnectRequest(ticketOrEndpoint: "ep-kbd"))
        let client = try XCTUnwrap(mockBackend.lastSessionClient)

        var capturedTracker = trackerA
        store.bindHardwareKeyReleaseHook(token: tokenA) {
            for hid in capturedTracker.drainTrackedOrdinaryKeyUps() {
                store.sendHardwareHidKey(hidUsage: hid, pressed: false, modifiersMask: 0)
            }
        }
        store.handleScenePhase(.inactive)
        XCTAssertTrue(capturedTracker.pressedHidUsages.isEmpty)
        XCTAssertTrue(client.sentHidEvents.contains(where: { $0.0 == 0x1A && $0.1 == false }))
        XCTAssertGreaterThanOrEqual(client.releaseModifiersCallCount, 1)

        // 4. 验证单例令牌守卫：新视图 B 先抢占所有权，随后旧视图 A dismantle 时绝不误清空单例回调！
        HardwareKeyboardTracker.claimOwnership(for: tokenB, activeOwnerToken: &activeOwner)
        XCTAssertFalse(HardwareKeyboardTracker.releaseOwnershipIfMatching(token: tokenA, activeOwnerToken: &activeOwner))
        XCTAssertEqual(activeOwner, tokenB)
        XCTAssertTrue(HardwareKeyboardTracker.releaseOwnershipIfMatching(token: tokenB, activeOwnerToken: &activeOwner))
        XCTAssertNil(activeOwner)
    }

    // MARK: - 3. 双指意图锁、120Hz 亚像素滚轮、放大抵边推屏与 Snug 惯性/急停物理测试

    /// 验证双指手势周期内意图单向锁定（缩放 vs 滚轮 vs 放大态视口平移）与 120Hz 亚像素滚轮余数守恒。
    func testTwoFingerIntentLockAndSubpixelWheelAccumulator() {
        // 1. 120Hz 慢速微滚：每帧仅 0.125pt（0.125 * 2.5 = 0.3125 < 0.5，旧版逐帧取整为 0），16 帧累计必须精确输出 -5 且总和严格守恒
        var acc = WheelScrollAccumulator(gain: WheelScrollGain.twoFinger)
        var totalY: Int32 = 0
        for _ in 0..<16 {
            if let step = acc.accumulate(dxPts: 0, dyPts: -0.125) {
                totalY += step.deltaY
            }
        }
        XCTAssertEqual(totalY, -5)
        XCTAssertEqual(acc.remainderY, 0.0, accuracy: 1e-9)
        XCTAssertEqual(WheelScrollAccumulator.naturalScrollSign, 1.0)

        // 2. 双指平行滚轮锁定后，即使中途手指间距抖动 `scaleDelta = 1.09` 也绝不串扰出 `.pinchZoom`
        var machine = PointerGestureMachine()
        _ = machine.onTwoFingerBegan()
        var wheelOutputs = machine.onTwoFingerGesture(
            scaleDelta: 1.002,
            centroidDeltaX: 0,
            centroidDeltaY: -12.0,
            focalPoint: ViewportPoint(x: 300, y: 200),
            mode: .mousePointer
        )
        XCTAssertEqual(machine.twoFingerLock.intent, .lockedWheel)
        wheelOutputs.append(
            contentsOf: machine.onTwoFingerGesture(
                scaleDelta: 1.09,
                centroidDeltaX: 0,
                centroidDeltaY: -6.0,
                focalPoint: ViewportPoint(x: 300, y: 200),
                mode: .mousePointer
            )
        )
        XCTAssertFalse(wheelOutputs.contains(where: {
            if case .pinchZoom = $0 { return true }
            return false
        }))
        XCTAssertTrue(wheelOutputs.allSatisfy {
            if case .wheel = $0 { return true }
            return false
        })
        machine.onTwoFingerEnded()
        XCTAssertEqual(machine.twoFingerLock.intent, .undecided)

        // 3. 「单指滚屏」放大态（`> 1.03x`）：双指平行滑动自动锁定为 `.lockedViewportPan` 平移本地视口
        _ = machine.onTwoFingerBegan()
        let zoomedTwoFinger = machine.onTwoFingerGesture(
            scaleDelta: 1.0,
            centroidDeltaX: 14.0,
            centroidDeltaY: -10.0,
            focalPoint: ViewportPoint(x: 400, y: 200),
            mode: .touchScroll,
            viewportZoomed: true
        )
        XCTAssertEqual(machine.twoFingerLock.intent, .lockedViewportPan)
        XCTAssertEqual(zoomedTwoFinger, [.panViewport(deltaX: 14.0, deltaY: -10.0)])
        machine.onTwoFingerEnded()
    }

    /// 验证放大态未开软键盘时光标抵边自动平滑推屏，以及 `.viewOnly` `1.0x` 下软键盘遮挡时的垂直平移修复。
    func testZoomedCursorEdgeAutoPushAndViewOnlyOccludedVerticalPan() {
        // 1. 2.4x 放大且无软键盘遮挡：将光标移向远端最右侧（x = 0.96），视口必须自动向左负向推屏将光标拉回可视区内
        var zoomed = SessionViewportState(
            containerSize: ViewportSize(width: 800, height: 400),
            videoWidth: 1600,
            videoHeight: 800,
            scale: 2.4,
            panX: 0,
            panY: 0,
            bottomOccludedPts: 0
        )
        zoomed = SessionViewportMath.followCursorInVisibleViewport(
            state: zoomed,
            cursorNormalized: NormalizedPoint(x: 0.96, y: 0.92)
        )
        XCTAssertLessThan(zoomed.panX, -100.0)
        XCTAssertLessThan(zoomed.panY, -50.0)
        let visiblePt = SessionViewportMath.normalizedToViewPoint(
            state: zoomed,
            norm: NormalizedPoint(x: 0.96, y: 0.92)
        )
        XCTAssertLessThanOrEqual(visiblePt.x, zoomed.containerSize.width)
        XCTAssertLessThanOrEqual(visiblePt.y, zoomed.visibleClippedHeight)

        // 2. `.viewOnly` `1.0x` 下底部被软键盘遮挡 160pt：允许垂直上滑平移查看底部被遮挡区域，且水平保持 0
        let occluded1x = SessionViewportState(
            containerSize: ViewportSize(width: 844, height: 390),
            videoWidth: 1920,
            videoHeight: 1080,
            scale: 1.0,
            panX: 0,
            panY: 0,
            bottomOccludedPts: 160.0
        )
        let pannedUp = SessionViewportMath.applyPan(state: occluded1x, deltaX: 40.0, deltaY: -120.0)
        XCTAssertEqual(pannedUp.panX, 0.0, accuracy: 0.0001)
        XCTAssertEqual(pannedUp.panY, -120.0, accuracy: 0.0001)
    }

    /// 验证 Snug 单指滚屏：`105ms` 采样、`>68ms` 停稳抑止、`2.6x` 主轴防斜漂、60/120Hz 帧率无关衰减及首毫秒 `MomentumBrake` 急停吞单击/接续滚动。
    func testSnugTouchScrollMomentumPhysicsAndFirstMillisecondBrake() {
        // 1. 停稳 > 68ms 后松手：必须抑止惯性不滑行
        var staleEngine = MomentumScrollEngine()
        staleEngine.recordSample(dx: 0, dy: -28, nowMs: 1_000)
        staleEngine.recordSample(dx: 0, dy: -32, nowMs: 1_020)
        XCTAssertFalse(staleEngine.launchIfNeeded(nowMs: 1_100)) // 距末样本 80ms > 68ms

        // 2. 主轴 > 2.6x 防斜漂锁定 + 60Hz vs 120Hz 帧率无关衰减一致性
        var engine60 = MomentumScrollEngine()
        var engine120 = MomentumScrollEngine()
        for idx in 0...5 {
            let t = 2_000.0 + Double(idx) * 16.0
            engine60.recordSample(dx: 3.0, dy: -24.0, nowMs: t) // |vy| = 8 * |vx| > 2.6x -> vx 锁定归零
            engine120.recordSample(dx: 3.0, dy: -24.0, nowMs: t)
        }
        XCTAssertTrue(engine60.launchIfNeeded(nowMs: 2_085))
        XCTAssertTrue(engine120.launchIfNeeded(nowMs: 2_085))
        XCTAssertEqual(engine60.velocityX, 0.0, accuracy: 0.0001)

        // 先喂首帧锚点 t=10.0，再经过相同物理时长 0.50s（60Hz 跑 30 帧 vs 120Hz 跑 60 帧）对比衰减后速度与滑行距离
        _ = engine60.tick(timestampSec: 10.0)
        _ = engine120.tick(timestampSec: 10.0)
        var dist60 = 0.0
        var dist120 = 0.0
        for step in 1...30 {
            if let d = engine60.tick(timestampSec: 10.0 + Double(step) / 60.0) { dist60 += d.dy }
        }
        for step in 1...60 {
            if let d = engine120.tick(timestampSec: 10.0 + Double(step) / 120.0) { dist120 += d.dy }
        }
        XCTAssertEqual(engine60.velocityY, engine120.velocityY, accuracy: 0.001)
        XCTAssertEqual(dist60, dist120, accuracy: abs(dist60) * 0.04)

        // 3. PointerGestureMachine 单指滚屏起滑 -> 首毫秒急停吞掉单击 -> 急停后继续拖动无缝接续滚屏且不误判双击拖拽
        var machine = PointerGestureMachine()
        // 先做一次普通轻点以制造 `firstTapUpTimeMs`（验证急停按住拖动绝不会在 280ms 窗内误判成双击左键拖拽）
        _ = machine.onSingleTouchDown(point: ViewportPoint(x: 200, y: 200), nowMs: 5_000, mode: .touchScroll)
        let normalTap = machine.onSingleTouchUp(point: ViewportPoint(x: 200, y: 200), nowMs: 5_030, mode: .touchScroll)
        XCTAssertEqual(normalTap, [.click(button: .left, point: ViewportPoint(x: 200, y: 200))])

        // 快速上划触发惯性滑行
        _ = machine.onSingleTouchDown(point: ViewportPoint(x: 200, y: 300), nowMs: 5_400, mode: .touchScroll)
        for i in 1...5 {
            _ = machine.onSingleTouchMove(
                point: ViewportPoint(x: 200, y: 300 - Double(i) * 28.0),
                nowMs: 5_400 + Int64(i * 16),
                mode: .touchScroll,
                viewportZoomed: false
            )
        }
        let liftOut = machine.onSingleTouchUp(point: ViewportPoint(x: 200, y: 160), nowMs: 5_490, mode: .touchScroll)
        XCTAssertEqual(liftOut, [.momentumLaunched])
        XCTAssertTrue(machine.isMomentumCoasting)

        // 滑行中第 1 次落下轻点：首毫秒急停 + 抬手吞掉单击！
        XCTAssertTrue(machine.brakeMomentumOnTouchDown())
        XCTAssertFalse(machine.isMomentumCoasting)
        XCTAssertTrue(machine.touchBrakedMomentum)
        _ = machine.onSingleTouchDown(point: ViewportPoint(x: 210, y: 210), nowMs: 5_530, mode: .touchScroll)
        let swallowedTap = machine.onSingleTouchUp(point: ViewportPoint(x: 210, y: 210), nowMs: 5_560, mode: .touchScroll)
        XCTAssertTrue(swallowedTap.isEmpty, "braking tap must be swallowed and never click remote button")
        XCTAssertFalse(machine.touchBrakedMomentum)

        // 再次进入滑行后，在 280ms 窗内按下并继续拖动：必须进入 `.touchScrolling` 接续滚动，绝不误判 `.tapAndHoldDragging`
        _ = machine.onSingleTouchDown(point: ViewportPoint(x: 200, y: 300), nowMs: 6_000, mode: .touchScroll)
        for i in 1...4 {
            _ = machine.onSingleTouchMove(
                point: ViewportPoint(x: 200, y: 300 - Double(i) * 30.0),
                nowMs: 6_000 + Int64(i * 16),
                mode: .touchScroll,
                viewportZoomed: false
            )
        }
        _ = machine.onSingleTouchUp(point: ViewportPoint(x: 200, y: 180), nowMs: 6_070, mode: .touchScroll)
        XCTAssertTrue(machine.isMomentumCoasting)

        XCTAssertTrue(machine.brakeMomentumOnTouchDown())
        _ = machine.onSingleTouchDown(point: ViewportPoint(x: 202, y: 182), nowMs: 6_110, mode: .touchScroll)
        let continuedScroll = machine.onSingleTouchMove(
            point: ViewportPoint(x: 202, y: 150),
            nowMs: 6_126,
            mode: .touchScroll,
            viewportZoomed: false
        )
        XCTAssertEqual(machine.phase, .touchScrolling)
        XCTAssertFalse(machine.leftButtonHeld)
        XCTAssertTrue(continuedScroll.contains(where: {
            if case .wheel = $0 { return true }
            return false
        }))
    }
}
