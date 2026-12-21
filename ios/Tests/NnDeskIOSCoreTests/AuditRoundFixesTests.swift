// @author kongweiguang

import Observation
import XCTest
@testable import NnDeskIOSCore

/// 二次深度审计（#85）根因修复回归单测套件：
/// 覆盖双指滚轮落点锚定与惯性滑行、全生命周期惯性刹停、单窗自适应转屏 `120ms` 防抖重同步与重接管、旧版主机特性位门禁以及 Clash `fake-ip-filter` 拼接。
final class AuditRoundFixesTests: XCTestCase {
    // MARK: - 1. 二字精炼操控模式文案与 Clash fake-ip-filter 幂等拼接

    func testInteractionModeCompactTitlesAndClashFakeIpFilterMerge() {
        XCTAssertEqual(SessionInteractionMode.mousePointer.compactTitle, "指针")
        XCTAssertEqual(SessionInteractionMode.directTouch.compactTitle, "触屏")
        XCTAssertEqual(SessionInteractionMode.touchScroll.compactTitle, "滚屏")
        XCTAssertEqual(SessionInteractionMode.viewOnly.compactTitle, "观看")

        // 1) 当 clashMihomoRules 仅含 rules 段时，自动拼入 dns.fake-ip-filter 段
        let separateDiag = MockMobileBackend.defaultMockDiagnosis(isLocalOnly: true)
        let mergedYaml = separateDiag.proxyRulesText(for: .clashMihomo)
        XCTAssertTrue(mergedYaml.contains("rules:"))
        XCTAssertTrue(mergedYaml.contains("dns:\n  fake-ip-filter:"))
        XCTAssertTrue(mergedYaml.contains("'+.nndesk.local'"))

        // 2) 当 Rust 已预嵌 fake-ip-filter 时，幂等返回绝不重复拼接两份 dns 段
        var preMergedDiag = separateDiag
        preMergedDiag.clashMihomoRules = """
        rules:
          - DOMAIN,stun.qq.com,DIRECT
        dns:
          fake-ip-filter:
            - 'stun.qq.com'
        """
        preMergedDiag.clashFakeIpFilter = "    - 'stun.qq.com'"
        let idempotentYaml = preMergedDiag.proxyRulesText(for: .clashMihomo)
        XCTAssertEqual(idempotentYaml.components(separatedBy: "fake-ip-filter:").count - 1, 1)
    }

    // MARK: - 2. 双指滚轮落点同步（直点/滚屏锚定中心，指针不瞬移）与松手 Snug 惯性滑行

    func testTwoFingerWheelCursorAnchoringAndMomentumCoastingAcrossModes() {
        var machine = PointerGestureMachine()
        let focal = ViewportPoint(x: 320, y: 180)

        // (A) 触屏直点模式：首次进入双指滚轮必须先将远端光标移至双指中心，松手后启动惯性滑行
        _ = machine.onTwoFingerBegan()
        var directOutputs: [PointerGestureOutput] = []
        for idx in 1...6 {
            let outs = machine.onTwoFingerGesture(
                scaleDelta: 1.0,
                centroidDeltaX: 0,
                centroidDeltaY: -12,
                focalPoint: focal,
                mode: .directTouch,
                viewportZoomed: false,
                nowMs: Int64(1000 + idx * 12)
            )
            directOutputs.append(contentsOf: outs)
        }
        let moveAbsInDirect = directOutputs.filter {
            if case .moveAbsolute(let pt) = $0 { return pt == focal }
            return false
        }
        XCTAssertEqual(moveAbsInDirect.count, 1, "触屏直点双指滚轮首帧必须精确发送一次 moveAbsolute(focalPoint)")

        let endDirect = machine.onTwoFingerEnded(nowMs: 1080, mode: .directTouch)
        XCTAssertEqual(endDirect, [.momentumLaunched], "触屏直点双指快速滚轮松手后应启动 Snug 惯性滑行")
        XCTAssertTrue(machine.isMomentumCoasting)

        // CADisplayLink 帧推进在 directTouch 下必须正常衰减输出滚轮
        _ = machine.onMomentumTick(timestampSec: 20.0, mode: .directTouch)
        let tickOut = machine.onMomentumTick(timestampSec: 20.0 + 1.0 / 60.0, mode: .directTouch)
        XCTAssertFalse(tickOut.isEmpty)

        // 首毫秒急停后轻点在 directTouch 下同样吞掉误点
        XCTAssertTrue(machine.brakeMomentumOnTouchDown())
        _ = machine.onSingleTouchDown(point: focal, nowMs: 1200, mode: .directTouch)
        let brakedTap = machine.onSingleTouchUp(point: focal, nowMs: 1240, mode: .directTouch)
        XCTAssertTrue(brakedTap.isEmpty, "双指滚轮惯性滑行中被单指轻点急停时不得误发左键单击")

        // (B) 鼠标指针模式：双指滚轮保持虚拟光标原位（不发 moveAbsolute），但松手同样具备丝滑惯性
        _ = machine.onTwoFingerBegan()
        var pointerOutputs: [PointerGestureOutput] = []
        for idx in 1...6 {
            let outs = machine.onTwoFingerGesture(
                scaleDelta: 1.0,
                centroidDeltaX: 0,
                centroidDeltaY: -14,
                focalPoint: focal,
                mode: .mousePointer,
                viewportZoomed: false,
                nowMs: Int64(2000 + idx * 12)
            )
            pointerOutputs.append(contentsOf: outs)
        }
        let moveAbsInPointer = pointerOutputs.contains {
            if case .moveAbsolute = $0 { return true }
            return false
        }
        XCTAssertFalse(moveAbsInPointer, "鼠标指针模式下双指触控板滚轮不得瞬移已有光标位置")
        let endPointer = machine.onTwoFingerEnded(nowMs: 2080, mode: .mousePointer)
        XCTAssertEqual(endPointer, [.momentumLaunched])
        let pointerTick = machine.onMomentumTick(timestampSec: 30.0, mode: .mousePointer)
        XCTAssertFalse(pointerTick.isEmpty)
    }

    // MARK: - 3. 全生命周期惯性刹停（开抽屉、弹内置 PC 键盘、转屏改尺寸、切模式、瞬态失焦）

    @MainActor
    func testRemoteSessionStoreBrakesMomentumOnDrawerKeyboardResizeAndModeSwitch() async {
        let backend = MockMobileBackend()
        let store = RemoteSessionStore(backend: backend)
        let ok = await store.connect(SessionConnectRequest(ticketOrEndpoint: "nndesk://peer", initialInteractionMode: .touchScroll))
        XCTAssertTrue(ok)
        store.updateViewportGeometry(size: ViewportSize(width: 844, height: 390), bottomOccludedPts: 0)

        var brakeCount = 0
        let token = UUID()
        store.bindMomentumBrakeHook(token: token) {
            brakeCount += 1
        }

        // 1) 弹出内置 PC 键盘
        store.setKeyboardMode(.builtinPc)
        XCTAssertEqual(brakeCount, 1)

        // 2) 打开控制中心抽屉
        store.activeDrawer = .controlCenter
        XCTAssertEqual(brakeCount, 2)
        store.activeDrawer = .none

        // 3) 屏幕旋转改变容器尺寸
        store.updateViewportGeometry(size: ViewportSize(width: 390, height: 844), bottomOccludedPts: 0)
        XCTAssertEqual(brakeCount, 3)

        // 4) 切换操控模式
        store.setInteractionMode(.mousePointer)
        XCTAssertEqual(brakeCount, 4)

        // 5) 系统通知栏下拉进入 .inactive
        store.handleScenePhase(.inactive)
        XCTAssertEqual(brakeCount, 5)

        store.unbindHardwareKeyReleaseHook(token: token)
    }

    // MARK: - 4. 单窗就地自适应：转屏 120ms 防抖重同步、软键盘零误发、userOverridden 重接管与旧版主机门禁

    @MainActor
    func testWindowFitDebouncedRotationResyncOverrideAndCapabilityGate() async throws {
        let backend = MockMobileBackend()
        let store = RemoteSessionStore(backend: backend)
        var lastToast: String?
        store.onToast = { msg, _ in lastToast = msg }

        let ok = await store.connect(SessionConnectRequest(ticketOrEndpoint: "nndesk://peer"))
        XCTAssertTrue(ok)
        let client = try XCTUnwrap(backend.lastSessionClient)

        // 首次手动开启横屏单窗自适应（844x390）
        await store.setMobileWindowFit(
            true,
            canvasWidthPt: 844,
            canvasHeightPt: 390,
            devicePixelRatioX100: 300,
            isTablet: false
        )
        try await Task.sleep(for: .milliseconds(15))
        XCTAssertEqual(client.windowFitCallHistory.count, 1)
        XCTAssertEqual(client.windowFitCallHistory.last?.widthPt, 844)

        // 软键盘开合不改变净画布尺寸（仍为 844x390）-> 零重复请求
        store.scheduleMobileWindowFitViewportResyncIfNeeded(
            unoccludedSize: ViewportSize(width: 844, height: 390),
            displayScale: 3.0,
            isTablet: false,
            debounceDuration: .milliseconds(30)
        )
        try await Task.sleep(for: .milliseconds(60))
        XCTAssertEqual(client.windowFitCallHistory.count, 1, "软键盘开合未改变容器净尺寸时不得重发窗口自适应请求")

        // 连续转屏过渡尺寸（500x600 -> 390x844）在防抖窗内合并为最终一次 390x844 请求
        store.scheduleMobileWindowFitViewportResyncIfNeeded(
            unoccludedSize: ViewportSize(width: 500, height: 600),
            displayScale: 3.0,
            isTablet: false,
            debounceDuration: .milliseconds(45)
        )
        try await Task.sleep(for: .milliseconds(15))
        store.scheduleMobileWindowFitViewportResyncIfNeeded(
            unoccludedSize: ViewportSize(width: 390, height: 844),
            displayScale: 3.0,
            isTablet: false,
            debounceDuration: .milliseconds(45)
        )
        try await Task.sleep(for: .milliseconds(90))
        XCTAssertEqual(client.windowFitCallHistory.count, 2, "防抖期内连续尺寸变化应合并为单次最终请求")
        XCTAssertEqual(client.windowFitCallHistory.last?.widthPt, 390)
        XCTAssertEqual(client.windowFitCallHistory.last?.heightPt, 844)

        // 宿主机前有人手动拖窗触发 userOverridden -> 暂停自动转屏重发；点击「重新接管适配」一键恢复
        client.simulateHostWindowFitUserOverridden()
        try await Task.sleep(for: .milliseconds(15))
        XCTAssertTrue(store.snapshot.mobileWindowFitUserOverridden)

        store.scheduleMobileWindowFitViewportResyncIfNeeded(
            unoccludedSize: ViewportSize(width: 844, height: 390),
            displayScale: 3.0,
            isTablet: false,
            debounceDuration: .milliseconds(25)
        )
        try await Task.sleep(for: .milliseconds(55))
        XCTAssertEqual(client.windowFitCallHistory.count, 2, "宿主机手动拖窗让权期间转屏不得强行抢回窗口")

        // 用户点击 `[重新接管适配]` 一键发送 enabled = true 即可立即清除 userOverridden
        await store.setMobileWindowFit(
            true,
            canvasWidthPt: 844,
            canvasHeightPt: 390,
            devicePixelRatioX100: 300,
            isTablet: false
        )
        try await Task.sleep(for: .milliseconds(15))
        XCTAssertEqual(client.windowFitCallHistory.count, 3)
        XCTAssertFalse(store.snapshot.mobileWindowFitUserOverridden)

        // 旧版被控端（supportsMobileViewportFit == false）严禁下发 v3 单窗/缩放指令并给出升级提示
        client.simulateLegacyHostWithoutViewportFit()
        try await Task.sleep(for: .milliseconds(15))
        XCTAssertFalse(store.snapshot.capabilities.supportsMobileViewportFit)

        await store.setMobileWindowFit(
            true,
            canvasWidthPt: 844,
            canvasHeightPt: 390,
            devicePixelRatioX100: 300,
            isTablet: false
        )
        await store.adjustRemoteFontZoom(delta: 1)
        XCTAssertEqual(client.windowFitCallHistory.count, 3)
        XCTAssertTrue(client.sentFontZoomDeltas.isEmpty)
        XCTAssertTrue(lastToast?.contains("升级远端电脑") == true)
    }

    // MARK: - 5. 真实 Rust UniFFI 落盘往返：默认操控模式设为「单指滚屏」绝不弹回「触屏直点」，重启原样恢复

    func testLiveRustBackendTouchScrollSettingsPersistenceRoundtrip() throws {
        final class InMemoryKeyStore: MasterKeyStorageProtocol, @unchecked Sendable {
            private let lock = NSLock()
            private var key: Data?
            func loadMasterKey() -> Data? { lock.withLock { key } }
            func storeMasterKey(_ newKey: Data) { lock.withLock { key = newKey } }
            func deleteMasterKey() { lock.withLock { key = nil } }
        }

        let tempRoot = FileManager.default.temporaryDirectory
            .appendingPathComponent("nndesk-touchscroll-pref-\(UUID().uuidString.prefix(8))", isDirectory: true)
        let filesDir = tempRoot.appendingPathComponent("files", isDirectory: true).path
        let cacheDir = tempRoot.appendingPathComponent("cache", isDirectory: true).path
        defer { try? FileManager.default.removeItem(at: tempRoot) }

        let keyStore = InMemoryKeyStore()
        let backend1 = try LiveRustMobileBackend(
            filesDir: filesDir,
            cacheDir: cacheDir,
            deviceName: "iPhone-Audit-Test",
            masterKeyStorage: keyStore
        )

        var prefs = backend1.loadSettings()
        prefs.defaultInteractionMode = .touchScroll
        let saved = try backend1.saveSettings(prefs)
        XCTAssertEqual(saved.defaultInteractionMode, .touchScroll, "保存『单指滚屏』后当场返回值必须保持 .touchScroll")

        // 模拟杀进程重启重新实例化 LiveRustMobileBackend，必须从 mobile_prefs.json 原样恢复 .touchScroll
        let backend2 = try LiveRustMobileBackend(
            filesDir: filesDir,
            cacheDir: cacheDir,
            deviceName: "iPhone-Audit-Test",
            masterKeyStorage: keyStore
        )
        let reloaded = backend2.loadSettings()
        XCTAssertEqual(reloaded.defaultInteractionMode, .touchScroll, "重启进程后默认操控模式必须恢复为 .touchScroll")
    }

    // MARK: - 6. @Observable 同步观察防自激回归（UIViewRepresentable.updateUIView 绑定钩子与幂等赋值零重入）

    @MainActor
    func testObservationTrackingDoesNotSelfTriggerOnHookBindingAndIdempotentWrites() {
        final class ChangeFlag: @unchecked Sendable {
            var count = 0
        }

        let store = RemoteSessionStore(backend: MockMobileBackend())
        store.updateViewportGeometry(size: ViewportSize(width: 844, height: 390), bottomOccludedPts: 0)
        let flag = ChangeFlag()
        let token = UUID()

        withObservationTracking {
            // 模拟 SwiftUI PlatformViewChild.updateValue() 在观察域内读取可观察属性并执行钩子注册、解绑与幂等更新
            _ = store.snapshot.interactionMode
            _ = store.viewport
            _ = store.stickyModifiers
            store.bindHardwareKeyReleaseHook(token: token) {}
            store.bindMomentumBrakeHook(token: token) {}
            store.bindHardwareKeyReleaseHook(token: token) {}
            store.releaseHardwareModifiersImmediately()
            store.updateViewportGeometry(size: ViewportSize(width: 844, height: 390), bottomOccludedPts: 0)
            store.unbindHardwareKeyReleaseHook(token: token)
        } onChange: {
            flag.count += 1
        }

        XCTAssertEqual(flag.count, 0, "updateUIView 观察域内注册/解绑内部钩子或幂等写入不得触发 @Observable 自激重绘循环")
    }

    // MARK: - 7. Wave 7 根因回归：IME 粘滞键释放顺序/防隐式 Shift与观看模式转屏门禁

    @MainActor
    func testWave7ImeOrderAndViewOnlyWindowFitGate() async throws {
        // 1) [P1-4] 粘滞 Ctrl 激活时敲自动大写 'C' 不得污染为 Ctrl+Shift+C；提交中文词组必须先释放修饰键再发 UnicodeText
        var arbiter = ImeInputArbiter()
        var sticky = StickyModifierMachine()
        _ = sticky.onModifierTap(.ctrl, nowMs: 100)
        let ctrlUpperC = arbiter.commitInsertText("C", stickyMachine: &sticky, nowMs: 200)
        guard case .wireCommands(let cCmds) = ctrlUpperC.first else {
            return XCTFail("Ctrl + C 应编码为 HID 组合命令")
        }
        let injectedShift = cCmds.contains { cmd in
            if case .hidKey(let usage, _, _) = cmd { return usage == SessionModifierKey.shift.hidUsage }
            return false
        }
        XCTAssertFalse(injectedShift, "非 Shift 粘滞修饰下输入大写字母不得隐式注入 Shift")

        _ = sticky.onModifierTap(.ctrl, nowMs: 300)
        let cjkOut = arbiter.commitInsertText("你好", stickyMachine: &sticky, nowMs: 400)
        XCTAssertEqual(cjkOut.count, 2)
        if case .wireCommands = cjkOut[0], case .unicodeText(let str) = cjkOut[1] {
            XCTAssertEqual(str, "你好")
        } else {
            XCTFail("多字符中文上屏必须先释放单次粘滞修饰键再下发 unicodeText")
        }

        // 2) [#159 C.2] 观看模式下转屏绝不触发单窗自适应重同步
        let backend = MockMobileBackend()
        let sessionStore = RemoteSessionStore(backend: backend)
        let ok = await sessionStore.connect(SessionConnectRequest(ticketOrEndpoint: "nndesk://peer"))
        XCTAssertTrue(ok)
        let client = try XCTUnwrap(backend.lastSessionClient)
        await sessionStore.setMobileWindowFit(true, canvasWidthPt: 844, canvasHeightPt: 390, devicePixelRatioX100: 300, isTablet: false)
        try await Task.sleep(for: .milliseconds(15))
        XCTAssertEqual(client.windowFitCallHistory.count, 1)

        sessionStore.setInteractionMode(.viewOnly)
        sessionStore.scheduleMobileWindowFitViewportResyncIfNeeded(
            unoccludedSize: ViewportSize(width: 390, height: 844),
            displayScale: 3.0,
            isTablet: false,
            debounceDuration: .milliseconds(25)
        )
        try await Task.sleep(for: .milliseconds(55))
        XCTAssertEqual(client.windowFitCallHistory.count, 1, "观看模式下转屏不得触发单窗自适应修改远端窗口")
    }
}
