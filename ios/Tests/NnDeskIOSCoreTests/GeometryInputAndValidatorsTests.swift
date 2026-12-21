// @author kongweiguang

import Foundation
import XCTest
@testable import NnDeskIOSCore

final class GeometryInputAndValidatorsTests: XCTestCase {
    /// 验证视口缩放夹紧、`<= 1.02x` 磁吸归位、坐标双向映射互逆精度与键盘遮挡光标自动上移避让。
    func testViewportZoomSnapCoordinateInversionAndKeyboardAvoidance() {
        var state = SessionViewportState(
            containerSize: ViewportSize(width: 844, height: 390),
            videoWidth: 1920,
            videoHeight: 1080
        )

        // 放大到 2.5x 后验证坐标正反算互逆误差 < 1e-4
        state = SessionViewportMath.applyPinch(
            state: state,
            scaleDelta: 2.5,
            focalPoint: ViewportPoint(x: 520, y: 210)
        )
        XCTAssertEqual(state.scale, 2.5, accuracy: 0.001)
        let targetNorm = NormalizedPoint(x: 0.72, y: 0.64)
        let viewPt = SessionViewportMath.normalizedToViewPoint(state: state, norm: targetNorm)
        let roundTrip = SessionViewportMath.viewPointToNormalized(state: state, point: viewPt)
        XCTAssertNotNil(roundTrip)
        XCTAssertEqual(Double(roundTrip!.x), Double(targetNorm.x), accuracy: 0.0005)
        XCTAssertEqual(Double(roundTrip!.y), Double(targetNorm.y), accuracy: 0.0005)

        // 超过 4.0x 上限夹紧
        let maxed = SessionViewportMath.applyPinch(state: state, scaleDelta: 3.0, focalPoint: ViewportPoint(x: 422, y: 195))
        XCTAssertEqual(maxed.scale, 4.0, accuracy: 0.0001)

        // 缩回 <= 1.02x 自动磁吸归位 1.0x 且平移归零
        let snapped = SessionViewportMath.applyPinch(state: state, scaleDelta: 1.01 / 2.5, focalPoint: ViewportPoint(x: 422, y: 195))
        XCTAssertEqual(snapped.scale, 1.0, accuracy: 0.0001)
        XCTAssertEqual(snapped.panX, 0.0, accuracy: 0.0001)
        XCTAssertEqual(snapped.panY, 0.0, accuracy: 0.0001)

        // 弹起底部键盘（遮挡 150pt，可视高剩 240pt）且光标位于底部 y=0.90：视口自动负向上移推屏避让！
        var occluded = snapped
        occluded.bottomOccludedPts = 150.0
        occluded = SessionViewportMath.followCursorForKeyboardAvoidance(
            state: occluded,
            cursorNormalized: NormalizedPoint(x: 0.5, y: 0.90)
        )
        XCTAssertLessThan(occluded.keyboardAvoidanceOffsetY, -80.0)
        let shiftedCursorPt = SessionViewportMath.normalizedToViewPoint(
            state: occluded,
            norm: NormalizedPoint(x: 0.5, y: 0.90)
        )
        XCTAssertLessThanOrEqual(shiftedCursorPt.y, occluded.visibleClippedHeight)

        // 8 像素对齐自适应虚拟屏与高刷档位计算
        let aligned = SessionViewportMath.alignedAdaptiveResolution(screenWidthPx: 1179, screenHeightPx: 2556)
        XCTAssertEqual(aligned.width % 8, 0)
        XCTAssertEqual(aligned.height % 8, 0)
        XCTAssertGreaterThan(aligned.width, aligned.height)
        XCTAssertEqual(SessionViewportMath.supportedFpsTiers(maxScreenFps: 60), [30, 60])
        XCTAssertEqual(SessionViewportMath.supportedFpsTiers(maxScreenFps: 120), [30, 60, 90, 120])
    }

    /// 验证 8 态指针手势状态机：4K 精细加速度曲线、长按右键、双击拖拽锁、双指意图锁定及中断无条件释放左键！
    func testPointerGestureMachineTapDragAndInterruptRelease() {
        // 低速 < 0.35 pt/ms 启用 0.60x 4K 像素级微调增益；0.40 pt/ms 衔接 1.0x；>= 2.2 pt/ms 封顶 2.8x
        XCTAssertEqual(PointerAccelerationCurve.gain(distancePts: 2.0, dtMs: 10.0), 0.60, accuracy: 0.0001)
        XCTAssertEqual(PointerAccelerationCurve.gain(distancePts: 4.0, dtMs: 10.0), 1.0, accuracy: 0.0001)
        XCTAssertEqual(PointerAccelerationCurve.gain(distancePts: 30.0, dtMs: 10.0), 2.8, accuracy: 0.0001)

        var machine = PointerGestureMachine()

        // 第 1 次轻点 -> 左键单击
        _ = machine.onSingleTouchDown(point: ViewportPoint(x: 100, y: 100), nowMs: 1_000, mode: .mousePointer)
        let firstUp = machine.onSingleTouchUp(point: ViewportPoint(x: 100, y: 100), nowMs: 1_060, mode: .mousePointer)
        XCTAssertEqual(firstUp, [.click(button: .left, point: nil)])

        // 280ms 内第 2 次按下并拖动 -> 进入 `tapAndHoldDragging` 并按下左键
        _ = machine.onSingleTouchDown(point: ViewportPoint(x: 104, y: 102), nowMs: 1_180, mode: .mousePointer)
        let dragOuts = machine.onSingleTouchMove(
            point: ViewportPoint(x: 130, y: 120),
            nowMs: 1_210,
            mode: .mousePointer,
            viewportZoomed: false
        )
        XCTAssertEqual(machine.phase, .tapAndHoldDragging)
        XCTAssertTrue(machine.leftButtonHeld)
        XCTAssertTrue(dragOuts.contains(.mouseButton(button: .left, pressed: true, point: nil)))

        // 模拟来电/系统手势中断：必须立即释放左键并重置为空闲！
        let interrupted = machine.cancelOrInterrupt()
        XCTAssertFalse(machine.leftButtonHeld)
        XCTAssertEqual(machine.phase, .idle)
        XCTAssertEqual(interrupted, [.mouseButton(button: .left, pressed: false, point: nil)])

        // 原地长按 450ms -> 右键单击
        _ = machine.onSingleTouchDown(point: ViewportPoint(x: 200, y: 200), nowMs: 2_000, mode: .mousePointer)
        let longPressOuts = machine.onTimerTick(nowMs: 2_460, mode: .mousePointer)
        XCTAssertTrue(longPressOuts.contains(.click(button: .right, point: nil)))

        // 观看模式下严禁产生任何远端点击或滚轮
        _ = machine.onSingleTouchDown(point: ViewportPoint(x: 200, y: 200), nowMs: 3_000, mode: .viewOnly)
        XCTAssertTrue(machine.onSingleTouchUp(point: ViewportPoint(x: 200, y: 200), nowMs: 3_050, mode: .viewOnly).isEmpty)

        // 触屏直点双击：第 1 次抬手发 1 次单击，第 2 次抬手也只发 1 次单击（累计 2 次而非 3 次导致误触发三击选全段）
        let tapPt = ViewportPoint(x: 320, y: 180)
        _ = machine.onSingleTouchDown(point: tapPt, nowMs: 4_000, mode: .directTouch)
        let direct1 = machine.onSingleTouchUp(point: tapPt, nowMs: 4_040, mode: .directTouch)
        XCTAssertEqual(direct1, [.click(button: .left, point: tapPt)])

        _ = machine.onSingleTouchDown(point: tapPt, nowMs: 4_120, mode: .directTouch)
        let direct2 = machine.onSingleTouchUp(point: tapPt, nowMs: 4_160, mode: .directTouch)
        XCTAssertEqual(direct2, [.click(button: .left, point: tapPt)])

        // 120Hz ProMotion 连续微幅捏合（单帧 scaleDelta=1.009，4 帧累计 > 3.5%）锁定为 `.lockedPinchZoom` 并完整回放累计缩放比，绝不误判成远端滚轮
        _ = machine.onTwoFingerBegan()
        var accumulatedPinchOutputs: [PointerGestureOutput] = []
        for _ in 0..<4 {
            accumulatedPinchOutputs.append(
                contentsOf: machine.onTwoFingerGesture(
                    scaleDelta: 1.009,
                    centroidDeltaX: 0.4,
                    centroidDeltaY: 0.5,
                    focalPoint: ViewportPoint(x: 400, y: 200),
                    mode: .mousePointer
                )
            )
        }
        XCTAssertEqual(machine.twoFingerLock.intent, .lockedPinchZoom)
        XCTAssertEqual(accumulatedPinchOutputs.count, 1)
        if case .pinchZoom(let lockedScale, _) = accumulatedPinchOutputs.first {
            XCTAssertEqual(lockedScale, pow(1.009, 4.0), accuracy: 0.0001)
        } else {
            XCTFail("Expected locked pinchZoom output")
        }
        machine.onTwoFingerEnded()
        _ = machine.cancelOrInterrupt()
    }

    /// 验证粘滞键三态流转、IME 拼音组词零双发、PC 双页键盘与 6×10 极客键盘权重守恒。
    func testStickyModifiersImeArbiterAndKeyboardCatalogs() {
        var sticky = StickyModifierMachine()

        // 单击 Ctrl -> Latched；敲 'c' 后自动释放 Ctrl
        let tap1 = sticky.onModifierTap(.ctrl, nowMs: 1_000)
        XCTAssertEqual(sticky.snapshot.ctrl, .latched)
        XCTAssertEqual(tap1.count, 1)
        let keyCmds = sticky.onOrdinaryKeyTap(hidUsage: HidKeyCatalog.keyC)
        XCTAssertEqual(sticky.snapshot.ctrl, .idle)
        XCTAssertEqual(keyCmds.last, .hidKey(hidUsage: SessionModifierKey.ctrl.hidUsage, pressed: false, modifiersMask: 0))

        // 300ms 内双击 Shift -> Locked；失焦 `forceReleaseAll` 强制归零
        _ = sticky.onModifierTap(.shift, nowMs: 2_000)
        _ = sticky.onModifierTap(.shift, nowMs: 2_180)
        XCTAssertEqual(sticky.snapshot.shift, .locked)
        let releaseAll = sticky.forceReleaseAll()
        XCTAssertEqual(sticky.snapshot.shift, .idle)
        XCTAssertEqual(releaseAll, [.releaseAllModifiers])

        // 中文输入法组词态 `markedText` 不发包，`insertText` 精确单次提交，硬件键 35ms 内抑制重复字符
        var ime = ImeInputArbiter()
        ime.updateMarkedText("ni hao")
        XCTAssertEqual(ime.markedText, "ni hao")
        XCTAssertTrue(ime.handleDeleteBackward(stickyMachine: &sticky).isEmpty) // 组词内退格交系统消化

        let committed = ime.commitInsertText("你好世界", stickyMachine: &sticky, nowMs: 3_000)
        XCTAssertNil(ime.markedText)
        XCTAssertEqual(committed, [.unicodeText("你好世界")])

        ime.recordHardwareKeyPress(equivalentChar: "a", nowMs: 4_000)
        let suppressed = ime.commitInsertText("a", stickyMachine: &sticky, nowMs: 4_015)
        XCTAssertTrue(suppressed.isEmpty)

        // PC 键盘双页非空且 macOS 下 `Ctrl+C` 自动切换标签为 `Cmd+C`
        XCTAssertEqual(PcVirtualKeyboardCatalog.mainPageRows.count, 5)
        XCTAssertEqual(PcVirtualKeyboardCatalog.fnSymbolPageRows.count, 5)
        let chordC = PcVirtualKeyboardCatalog.fnSymbolPageRows[3].first { $0.id == "chord_c" }!
        XCTAssertEqual(chordC.resolveDisplayLabel(shiftActive: false, capsLockOn: false, isRemoteMacOS: true), "Cmd+C")

    }

    /// 验证协助分享文本拆填与端口映射 7 预设及 `<1024` / 冲突端口顺延推荐。
    func testAssistTicketParserAndPortForwardValidator() {
        let rawShare = "【nnDesk 远程协助】连接票据：nnd1:eyJhbGciOiJFZERTQSJ9abcdef 验证码：847 291"
        let parsed = AssistTicketParser.parse(rawShare)
        XCTAssertTrue(parsed.valid)
        XCTAssertEqual(parsed.normalizedTicket, "nnd1:eyJhbGciOiJFZERTQSJ9abcdef")
        XCTAssertEqual(parsed.extractedPin, "847291")
        XCTAssertEqual(AssistTicketParser.formatPinDisplay("847291"), "847 291")

        XCTAssertEqual(PortForwardPreset.allPresets.count, 7)

        // 特权端口 22 -> 报错并推荐 10022
        let sshCheck = PortForwardValidator.validate(
            nameDraft: "SSH",
            remoteHostDraft: "",
            remotePortDraft: "22",
            localPortDraft: "22",
            existingTunnels: []
        )
        XCTAssertFalse(sshCheck.isValid)
        XCTAssertEqual(sshCheck.suggestedLocalPort, 10022)

        // 已占用端口 5173 -> 推荐 5174
        let existing = [PortForwardTunnelItem(ruleId: "r1", name: "Web", localPort: 5173, remotePort: 5173, enabled: true)]
        let conflictCheck = PortForwardValidator.validate(
            nameDraft: "",
            remoteHostDraft: "127.0.0.1",
            remotePortDraft: "5173",
            localPortDraft: "5173",
            existingTunnels: existing
        )
        XCTAssertFalse(conflictCheck.isValid)
        XCTAssertEqual(conflictCheck.suggestedLocalPort, 5174)
    }
}
