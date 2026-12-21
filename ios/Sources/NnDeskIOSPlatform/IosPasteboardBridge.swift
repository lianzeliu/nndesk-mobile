// @author kongweiguang

import Foundation

#if canImport(UIKit)
import UIKit
#endif

/// 零隐私骚扰的 iOS 系统粘贴板按需桥接工具。
///
/// 隐私合规铁律：
/// - **严禁在 App 冷启动、切回前台或切 Tab 时自动后台读取 `UIPasteboard.general`**，
///   杜绝频繁触发 iOS 16+ 系统顶部的“nnDesk 想要从 XX 粘贴”隐私横幅骚扰；
/// - 仅在用户主动点击「粘贴识别口令」、「发送剪贴板」时单次调用 `readPlainTextOnUserAction()`。
public enum IosPasteboardBridge {
    /// 用户显式触发动作时单次读取系统粘贴板纯文本；先检查 `hasStrings` 元数据避免无文本时无意义读取。
    @MainActor
    public static func readPlainTextOnUserAction() -> String? {
        #if canImport(UIKit)
        let pb = UIPasteboard.general
        guard pb.hasStrings else { return nil }
        return pb.string
        #else
        return nil
        #endif
    }

    /// 将纯文本写入系统粘贴板（供点击复制本机 `EndpointId`或复制端口映射地址使用）。
    @MainActor
    public static func writePlainText(_ text: String) {
        guard !text.isEmpty else { return }
        #if canImport(UIKit)
        UIPasteboard.general.string = text
        #endif
    }
}
