// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import NnDeskIOSCore
import NnDeskIOSMedia
import NnDeskIOSPlatform
import SwiftUI
import UIKit

/// `nnDesk` iOS / iPadOS 原生应用入口：
/// - 组装共享 Rust 内核运行时容器 `AppContainer` 与 Keychain / VideoToolbox / CoreAudio / 安全作用域文件桥；
/// - 注入全局 `NnDeskThemeScope` 同步 SwiftUI 与 `UIWindowScene` 明暗外观及减动效门禁；
/// - 启动后异步执行 `container.bootstrap()` 初始化加密节点与设备同步。
@main
@MainActor
public struct NnDeskIOSApp: App {
    @UIApplicationDelegateAdaptor(NnDeskAppDelegate.self) private var appDelegate
    @State private var container: AppContainer

    public init() {
        let rawName = UIDevice.current.name.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolvedName = rawName.isEmpty ? "nnDesk iOS" : rawName
        let builtContainer = AppContainer.makeDefault(
            masterKeyProvider: KeychainMasterKeyProvider(),
            videoRenderer: SampleBufferVideoRendererEngine(),
            audioEngine: CoreAudioSessionEngine(),
            fileStreamBridge: SecurityScopedFileStreamer(),
            networkObserver: IosNetworkPathObserver(),
            deviceName: resolvedName
        )
        // 接通远端桌面剪贴板回写至 iOS 系统剪贴板（UIPasteboard），完成双向剪贴板闭环。
        builtContainer.sessionStore.onRemoteClipboardReceived = { text in
            IosPasteboardBridge.writePlainText(text)
        }
        _container = State(initialValue: builtContainer)
    }

    public var body: some Scene {
        WindowGroup {
            NnDeskThemeScope(
                themeMode: container.consoleStore.settings.themeMode,
                appReduceMotion: container.consoleStore.settings.reduceMotion
            ) {
                RootNavigationHost(container: container)
            }
            .task {
                await container.bootstrap()
            }
        }
    }
}
#else
/// 非 UIKit 平台（WSL2 / Linux `swift build` 静态编译门禁）模块锚点，配合 `xtool 1.24.0` 单一 `.library` 产品契约。
public enum NnDeskAppLinuxAnchor {}
#endif
