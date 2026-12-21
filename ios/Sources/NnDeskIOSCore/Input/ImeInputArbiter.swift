// @author kongweiguang

import Foundation

/// 远控会话系统输入法（IME）与物理外接键盘去重仲裁输出。
public enum SessionImeSubmission: Equatable, Sendable {
    case wireCommands([KeyboardWireCommand])
    case unicodeText(String)
}

/// 根治 iOS 中文输入法拼音组词双发、空缓冲吞退格与外接硬件键盘同帧重复提交的纯状态机。
///
/// 设计约束（对应架构挑刺大坑 #4）：
/// - `setMarkedText` 期间仅记录组词预览 `markedText`，**绝不向远端发送任何未上屏拼音字母**；
/// - `insertText` 触发时清空 `markedText`：若当前存在激活的 `Ctrl / Alt / Win` 粘滞键且输入为单个 ASCII 字符，
///   自动转为对应的 HID 组合键（如系统键盘下点 `Ctrl` 再敲 `c` 真实触发远端 `Ctrl+C`）；
///   若为纯单键可打印 ASCII 且无组词上下文，可走 HID 或 UnicodeText；整句中文直接单次发送 `UnicodeText`；
/// - 物理硬件键 `pressesBegan` 已直发 HID 时，在 `hardwareSuppressWindowMs`（`35ms`）窗口内拦截 UIKit 顺带派发的重复 `insertText`！
public struct ImeInputArbiter: Sendable {
    public static let hardwareSuppressWindowMs: Int64 = 35

    public private(set) var markedText: String?
    private var lastHardwareAsciiChar: Character?
    private var lastHardwareKeyMs: Int64 = -10_000

    public init() {}

    /// 更新拼音/日文候选组词预览文本（绝不发包）。
    public mutating func updateMarkedText(_ raw: String?) {
        if let raw, !raw.isEmpty {
            markedText = raw
        } else {
            markedText = nil
        }
    }

    /// 取消组词态。
    public mutating func unmarkText() {
        markedText = nil
    }

    /// 记录硬件键盘直接按下的 HID 键，用于抑制同帧 UIKit `UIKeyInput.insertText` 造成的双发字符。
    public mutating func recordHardwareKeyPress(equivalentChar: Character?, nowMs: Int64) {
        lastHardwareAsciiChar = equivalentChar
        lastHardwareKeyMs = nowMs
    }

    /// 处理 `UIKeyInput.insertText(_:)` 最终上屏文本，返回精确单次远端输入指令。
    public mutating func commitInsertText(
        _ text: String,
        stickyMachine: inout StickyModifierMachine,
        nowMs: Int64
    ) -> [SessionImeSubmission] {
        markedText = nil
        guard !text.isEmpty else { return [] }

        // 拦截外接蓝牙/妙控键盘已通过 `pressesBegan` 发送过 HID 的同帧重复单字符。
        if text.count == 1,
           let ch = text.first,
           ch == lastHardwareAsciiChar,
           nowMs - lastHardwareKeyMs <= Self.hardwareSuppressWindowMs
        {
            lastHardwareAsciiChar = nil
            return []
        }

        if text == "\n" || text == "\r" {
            return [.wireCommands(stickyMachine.onOrdinaryKeyTap(hidUsage: HidKeyCatalog.enter))]
        }
        if text == "\t" {
            return [.wireCommands(stickyMachine.onOrdinaryKeyTap(hidUsage: HidKeyCatalog.tab))]
        }

        // 若单字符 ASCII 且存在粘滞修饰键（如 Ctrl / Alt / Win / Shift），走标准 HID 扫描码保证快捷键 100% 生效。
        if text.count == 1,
           let ch = text.first,
           let combo = HidKeyCatalog.resolveAsciiChar(ch),
           stickyMachine.snapshot.activeBitmask != 0
        {
            // 存在非 Shift 粘滞修饰键（Ctrl/Alt/Win）且输入为字母时，屏蔽软键盘首字母自动大写带来的隐式 Shift，
            // 防止「点 Ctrl 再敲自动大写的 C」被误发为 Ctrl+Shift+C。
            let snap = stickyMachine.snapshot
            let hasNonShiftMod = snap.isCtrlActive || snap.isAltActive || snap.isWinActive
            let effectiveExtraShift = (hasNonShiftMod && ch.isLetter) ? false : combo.withShift
            let cmds = stickyMachine.onOrdinaryKeyTap(hidUsage: combo.hidUsage, extraShift: effectiveExtraShift)
            return [.wireCommands(cmds)]
        }

        // 多字符或中文词组上屏前先释放单次粘滞修饰键，防止远端在按住 Ctrl/Alt/Win 状态下收到 Unicode 注入导致吞字或误触快捷键。
        var results: [SessionImeSubmission] = []
        let releaseCmds = stickyMachine.onPointerClickCompleted()
        if !releaseCmds.isEmpty {
            results.append(.wireCommands(releaseCmds))
        }
        results.append(.unicodeText(text))
        return results
    }

    /// 处理 `UIKeyInput.deleteBackward()`：组词中由系统自行消化；非组词态恒发送 HID Backspace（空缓冲亦永不失效）。
    public mutating func handleDeleteBackward(
        stickyMachine: inout StickyModifierMachine
    ) -> [KeyboardWireCommand] {
        if markedText != nil {
            return []
        }
        return stickyMachine.onOrdinaryKeyTap(hidUsage: HidKeyCatalog.backspace)
    }
}
