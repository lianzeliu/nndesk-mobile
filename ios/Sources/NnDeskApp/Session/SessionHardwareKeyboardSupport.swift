// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import Foundation
import NnDeskIOSCore
import UIKit
#if canImport(GameController)
import GameController
#endif

/// `UITextInput` 虚拟文档游标位置对象（以 UTF-16 偏移量度量前导哨兵字符 + 拼音组词缓冲，供会话输入桥使用）。
public final class SessionTextPosition: UITextPosition {
    public let offset: Int

    public init(offset: Int) {
        self.offset = max(0, offset)
        super.init()
    }
}

/// `UITextInput` 虚拟文档区间对象（供 `SessionKeyInputControl` 使用）。
public final class SessionTextRange: UITextRange {
    public let startOffset: Int
    public let endOffset: Int

    public init(startOffset: Int, endOffset: Int) {
        let lo = max(0, min(startOffset, endOffset))
        let hi = max(lo, max(startOffset, endOffset))
        self.startOffset = lo
        self.endOffset = hi
        super.init()
    }

    public override var start: UITextPosition {
        SessionTextPosition(offset: startOffset)
    }

    public override var end: UITextPosition {
        SessionTextPosition(offset: endOffset)
    }

    public override var isEmpty: Bool {
        startOffset == endOffset
    }
}

// MARK: - SessionKeyInputControl 系统输入法模式下外接物理键盘按需分流扩展

extension SessionKeyInputControl {
    /// `systemIme` 模式下处理外接物理键盘按下：
    /// - 拼音组词进行中时全量交由 `super.pressesBegan` 驱动候选词翻页与数字选词；
    /// - 空组词缓冲时，仅拦截控制/导航/功能键及带 `Ctrl/Alt/Cmd` 修饰的快捷键直发 HID，
    ///   普通无修饰可打印键放行给 `super.pressesBegan` 触发系统中文拼音 `setMarkedText`，杜绝首字母被吞。
    public override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if let markedBuffer, !markedBuffer.isEmpty {
            super.pressesBegan(presses, with: event)
            return
        }

        var unhandled: Set<UIPress> = []
        for press in presses {
            guard let key = press.key else {
                unhandled.insert(press)
                continue
            }
            let rawHid = Int32(key.keyCode.rawValue)
            guard HardwareKeyboardTracker.isValidHidUsage(rawHid),
                  Self.shouldInterceptHardwareKeyInSystemIme(key: key, rawHid: rawHid)
            else {
                unhandled.insert(press)
                continue
            }
            pressedHardwareUsages.insert(rawHid)
            if !key.characters.isEmpty {
                lastHardwareEchoText = key.characters
                lastHardwareEchoTimestamp = ProcessInfo.processInfo.systemUptime
            }
            let modMask = Self.modifierBitmask(from: key.modifierFlags)
            onHardwareHidKey?(rawHid, true, modMask)
        }
        if !unhandled.isEmpty {
            super.pressesBegan(unhandled, with: event)
        }
    }

    public override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        var unhandled: Set<UIPress> = []
        for press in presses {
            guard let key = press.key else {
                unhandled.insert(press)
                continue
            }
            let rawHid = Int32(key.keyCode.rawValue)
            if pressedHardwareUsages.remove(rawHid) != nil {
                let modMask = Self.modifierBitmask(from: key.modifierFlags)
                onHardwareHidKey?(rawHid, false, modMask)
            } else {
                unhandled.insert(press)
            }
        }
        if !unhandled.isEmpty {
            super.pressesEnded(unhandled, with: event)
        }
    }

    public override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        releaseTrackedHardwareKeys()
        super.pressesCancelled(presses, with: event)
    }

    /// 判定在 `systemIme` 模式下该物理按键是否应绕过系统输入法直接作为 USB HID 发送。
    public static func shouldInterceptHardwareKeyInSystemIme(key: UIKey, rawHid: Int32) -> Bool {
        let flags = key.modifierFlags
        if flags.contains(.control) || flags.contains(.alternate) || flags.contains(.command) {
            return true
        }
        if (0x3A...0x45).contains(rawHid) || (0x68...0x73).contains(rawHid) {
            return true
        }
        switch key.keyCode {
        case .keyboardEscape,
             .keyboardTab,
             .keyboardReturnOrEnter,
             .keypadEnter,
             .keyboardDeleteOrBackspace,
             .keyboardDeleteForward,
             .keyboardInsert,
             .keyboardUpArrow,
             .keyboardDownArrow,
             .keyboardLeftArrow,
             .keyboardRightArrow,
             .keyboardHome,
             .keyboardEnd,
             .keyboardPageUp,
             .keyboardPageDown:
            return true
        default:
            return false
        }
    }
}

// MARK: - TouchGestureHostUIView 外接物理键盘（GCKeyboard + UIPresses）零卡键与防串视图直通扩展

extension TouchGestureHostUIView {
    public override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        #if canImport(GameController)
        if GCKeyboard.coalesced != nil {
            // 已由 GCKeyboard 硬件通道接管时避免与 UIKit 响应链重复派发。
            return
        }
        #endif
        guard isCanvasFirstResponderDesired, store?.snapshot.interactionMode != .viewOnly else {
            super.pressesBegan(presses, with: event)
            return
        }
        var unhandled: Set<UIPress> = []
        for press in presses {
            guard let key = press.key else {
                unhandled.insert(press)
                continue
            }
            let hid = Int32(key.keyCode.rawValue)
            guard HardwareKeyboardTracker.isValidHidUsage(hid) else {
                unhandled.insert(press)
                continue
            }
            onExternalKeyboardDetected?()
            pressedResponderHidUsages.insert(hid)
            let mask = SessionKeyInputControl.modifierBitmask(from: key.modifierFlags)
            store?.sendHardwareHidKey(
                hidUsage: hid,
                pressed: true,
                modifiersMask: mask,
                equivalentChar: key.characters.first
            )
        }
        if !unhandled.isEmpty {
            super.pressesBegan(unhandled, with: event)
        }
    }

    public override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        #if canImport(GameController)
        if GCKeyboard.coalesced != nil {
            return
        }
        #endif
        var unhandled: Set<UIPress> = []
        for press in presses {
            guard let key = press.key else {
                unhandled.insert(press)
                continue
            }
            let hid = Int32(key.keyCode.rawValue)
            if pressedResponderHidUsages.remove(hid) != nil {
                let mask = isCanvasFirstResponderDesired
                    ? SessionKeyInputControl.modifierBitmask(from: key.modifierFlags)
                    : 0
                store?.sendHardwareHidKey(hidUsage: hid, pressed: false, modifiersMask: mask)
            } else {
                unhandled.insert(press)
            }
        }
        if !unhandled.isEmpty {
            super.pressesEnded(unhandled, with: event)
        }
    }

    public override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        releaseAllTrackedHardwareKeys(notifyStoreModifiers: true)
        super.pressesCancelled(presses, with: event)
    }

    /// 立即排空补发本视图跟踪的全部已按下非修饰普通键 `HID keyUp` 并按需触发 `releaseAllModifiers()`。
    ///
    /// 设计原因与约束：
    /// - 覆盖 `GCKeyboard`（`hardwareKeyboardTracker.pressedHidUsages`）与 `UIPresses`（`pressedResponderHidUsages`）双通道；
    /// - 以 `isReleasingHardwareKeys` 重入守卫消除与 `RemoteSessionStore.releaseAllModifiersAndLocks()` 双向联动时的递归。
    func releaseAllTrackedHardwareKeys(notifyStoreModifiers: Bool, deferStoreMutation: Bool = false) {
        guard !isReleasingHardwareKeys else { return }
        isReleasingHardwareKeys = true
        defer { isReleasingHardwareKeys = false }

        let hadGCKeys = hardwareKeyboardTracker.hasTrackedPressedKeys
        let gcOrdinaryKeyUps = hardwareKeyboardTracker.drainTrackedOrdinaryKeyUps()

        let responderKeyUps = pressedResponderHidUsages.sorted()
        pressedResponderHidUsages.removeAll()

        var releasedSet = Set<Int32>()
        for hid in gcOrdinaryKeyUps where releasedSet.insert(hid).inserted {
            store?.sendHardwareHidKey(hidUsage: hid, pressed: false, modifiersMask: 0)
        }
        for hid in responderKeyUps where releasedSet.insert(hid).inserted {
            store?.sendHardwareHidKey(hidUsage: hid, pressed: false, modifiersMask: 0)
        }

        if notifyStoreModifiers || hadGCKeys || !responderKeyUps.isEmpty {
            if deferStoreMutation {
                let targetStore = store
                Task { @MainActor in
                    targetStore?.releaseHardwareModifiersImmediately()
                }
            } else {
                store?.releaseHardwareModifiersImmediately()
            }
        }
    }

    /// 监听应用级失焦与退后台通知（下拉控制中心/通知栏、iPad 分屏切焦、按 Home 退后台），首时间排空全部物理按键。
    func setupAppLifecycleKeyboardReleaseObservers() {
        let center = NotificationCenter.default
        let names: [Notification.Name] = [
            UIApplication.willResignActiveNotification,
            UIApplication.didEnterBackgroundNotification,
        ]
        for name in names {
            let token = center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.stopMomentumCoasting()
                    self?.releaseAllTrackedHardwareKeys(notifyStoreModifiers: true)
                }
            }
            appLifecycleObservers.append(token)
        }
    }

    func setupGameControllerKeyboardObserver() {
        #if canImport(GameController)
        attachCoalescedGCKeyboardIfAvailable()
        gcConnectObserver = NotificationCenter.default.addObserver(
            forName: .GCKeyboardDidConnect,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.attachCoalescedGCKeyboardIfAvailable()
            }
        }
        #endif
    }

    /// 当当前视图期望接收画布物理键盘且全局单例令牌不属于自己时，重新声明绑定回调。
    func ensureCoalescedGCKeyboardOwnershipIfNeeded() {
        #if canImport(GameController)
        guard Self.activeGCKeyboardOwnerToken != instanceToken else { return }
        attachCoalescedGCKeyboardIfAvailable()
        #endif
    }

    /// 视图销毁（`dismantleUIView`）时拆除通知观察者，且**仅当全局单例令牌匹配自身 `instanceToken`** 时才置 `keyChangedHandler = nil`。
    func teardownKeyboardObserversOnDismantle() {
        for obs in appLifecycleObservers {
            NotificationCenter.default.removeObserver(obs)
        }
        appLifecycleObservers.removeAll()

        #if canImport(GameController)
        if let obs = gcConnectObserver {
            NotificationCenter.default.removeObserver(obs)
            gcConnectObserver = nil
        }
        if HardwareKeyboardTracker.releaseOwnershipIfMatching(
            token: instanceToken,
            activeOwnerToken: &Self.activeGCKeyboardOwnerToken
        ) {
            boundGCKeyboard?.keyChangedHandler = nil
        }
        boundGCKeyboard = nil
        #endif
    }

    #if canImport(GameController)
    func attachCoalescedGCKeyboardIfAvailable() {
        guard let input = GCKeyboard.coalesced?.keyboardInput else { return }
        boundGCKeyboard = input
        let ownerToken = instanceToken
        HardwareKeyboardTracker.claimOwnership(for: ownerToken, activeOwnerToken: &Self.activeGCKeyboardOwnerToken)

        input.keyChangedHandler = { [weak self] keyboard, _, keyCode, pressed in
            let rawHid = Int32(keyCode.rawValue)
            guard HardwareKeyboardTracker.isValidHidUsage(rawHid) else { return }
            var modMask: Int32 = 0
            if keyboard.button(forKeyCode: .leftShift)?.isPressed == true
                || keyboard.button(forKeyCode: .rightShift)?.isPressed == true { modMask |= 1 << 0 }
            if keyboard.button(forKeyCode: .leftControl)?.isPressed == true
                || keyboard.button(forKeyCode: .rightControl)?.isPressed == true { modMask |= 1 << 1 }
            if keyboard.button(forKeyCode: .leftAlt)?.isPressed == true
                || keyboard.button(forKeyCode: .rightAlt)?.isPressed == true { modMask |= 1 << 2 }
            if keyboard.button(forKeyCode: .leftGUI)?.isPressed == true
                || keyboard.button(forKeyCode: .rightGUI)?.isPressed == true { modMask |= 1 << 3 }

            let resolvedModMask = modMask
            Task { @MainActor [weak self] in
                guard let self else { return }
                let mode = self.store?.snapshot.interactionMode ?? .viewOnly
                let decision = self.hardwareKeyboardTracker.handleKeyChanged(
                    rawHid: rawHid,
                    pressed: pressed,
                    modifiersMask: resolvedModMask,
                    isCanvasFirstResponderDesired: self.isCanvasFirstResponderDesired,
                    interactionMode: mode,
                    activeOwnerToken: Self.activeGCKeyboardOwnerToken
                )
                switch decision {
                case .ignore:
                    return
                case .forward(let hidUsage, let isDown, let effectiveMask, let notifyExternal):
                    if notifyExternal {
                        self.onExternalKeyboardDetected?()
                    }
                    self.store?.sendHardwareHidKey(
                        hidUsage: hidUsage,
                        pressed: isDown,
                        modifiersMask: effectiveMask
                    )
                }
            }
        }
    }
    #endif
}
#endif
