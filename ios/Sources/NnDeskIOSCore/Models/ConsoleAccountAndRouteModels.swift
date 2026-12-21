// @author kongweiguang

import Foundation

/// 应用前后台三态生命周期相位（1:1 对齐 SwiftUI `ScenePhase`，保持核心层零 UI 框架依赖）。
///
/// 设计原因：严格区分 `.inactive`（下拉系统通知栏/控制中心或 iPad 分屏失焦，画面仍可见）与 `.background`（真正退后台/锁屏），
/// 避免 `.inactive` 误停视频硬解造成肉眼可见冻屏，同时确保 `.inactive` 首时间释放物理键与修饰键防卡键。
public enum AppScenePhase: String, Equatable, Sendable {
    case active
    case inactive
    case background
}

/// 自建服务器连通测速探测结果。
public struct ServerProbeSnapshot: Equatable, Sendable {
    public let latencyMs: Int
    public let serverVersion: String
    public let registrationMode: String
    public let relayStatus: String
    public let relayUrl: String?
    public let relayQuicPort: Int?

    public init(
        latencyMs: Int,
        serverVersion: String,
        registrationMode: String,
        relayStatus: String,
        relayUrl: String? = nil,
        relayQuicPort: Int? = nil
    ) {
        self.latencyMs = latencyMs
        self.serverVersion = serverVersion
        self.registrationMode = registrationMode
        self.relayStatus = relayStatus
        self.relayUrl = relayUrl
        self.relayQuicPort = relayQuicPort
    }
}

/// 自建服账号登录与受控电脑同步快照。
public struct AccountSnapshot: Equatable, Sendable {
    public var signedIn: Bool
    public var username: String?
    public var serverUrl: String
    public var syncSummary: String
    public var syncedHostCount: Int
    public var lastSyncedUnixSecs: Int64?
    public var advertisedRelayUrl: String?
    public var relayQuicPort: Int?

    public init(
        signedIn: Bool = false,
        username: String? = nil,
        serverUrl: String = "",
        syncSummary: String = "未登录自建服务器",
        syncedHostCount: Int = 0,
        lastSyncedUnixSecs: Int64? = nil,
        advertisedRelayUrl: String? = nil,
        relayQuicPort: Int? = nil
    ) {
        self.signedIn = signedIn
        self.username = username
        self.serverUrl = serverUrl
        self.syncSummary = syncSummary
        self.syncedHostCount = syncedHostCount
        self.lastSyncedUnixSecs = lastSyncedUnixSecs
        self.advertisedRelayUrl = advertisedRelayUrl
        self.relayQuicPort = relayQuicPort
    }

    /// 是否处于旧版自建服只读降级模式（服务端尚未支持移动端 `controller` 注册，无法下发免密白名单）。
    public var isLegacyServerMode: Bool {
        signedIn && syncSummary.contains("兼容旧服")
    }

    /// 面向「我的」账号卡片展示的去重同步状态文案：直接复用内核已拼好的完整摘要，避免重复出现「已同步 N 台」。
    public var displaySyncStatusLine: String {
        let trimmed = syncSummary.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.hasPrefix("已同步") {
            return trimmed
        }
        if trimmed.isEmpty {
            return "已同步 \(syncedHostCount) 台电脑"
        }
        return "已同步 \(syncedHostCount) 台电脑 · \(trimmed)"
    }
}

/// 「我的」页面可持久化偏好设置模型。
public struct AppPreferences: Equatable, Codable, Sendable {
    public var deviceName: String
    public var themeMode: NnDeskThemeMode
    public var reduceMotion: Bool
    public var defaultInteractionMode: SessionInteractionMode
    public var defaultQualityPreset: StreamQualityPreset
    public var defaultTargetFps: Int
    public var defaultLandscape: Bool
    public var audioEnabled: Bool
    public var clipboardSyncEnabled: Bool
    public var autoReadClipboardAssist: Bool
    public var relayMode: RelayRoutingMode
    public var customRelayUrls: [String]
    public var accessKey: String

    public init(
        deviceName: String = "nnDesk iOS",
        themeMode: NnDeskThemeMode = .system,
        reduceMotion: Bool = false,
        defaultInteractionMode: SessionInteractionMode = .mousePointer,
        defaultQualityPreset: StreamQualityPreset = .auto,
        defaultTargetFps: Int = 60,
        defaultLandscape: Bool = true,
        audioEnabled: Bool = true,
        clipboardSyncEnabled: Bool = true,
        autoReadClipboardAssist: Bool = false,
        relayMode: RelayRoutingMode = .customServer,
        customRelayUrls: [String] = [],
        accessKey: String = ""
    ) {
        self.deviceName = deviceName
        self.themeMode = themeMode
        self.reduceMotion = reduceMotion
        self.defaultInteractionMode = defaultInteractionMode
        self.defaultQualityPreset = defaultQualityPreset
        self.defaultTargetFps = defaultTargetFps
        self.defaultLandscape = defaultLandscape
        self.audioEnabled = audioEnabled
        self.clipboardSyncEnabled = clipboardSyncEnabled
        self.autoReadClipboardAssist = autoReadClipboardAssist
        self.relayMode = relayMode
        self.customRelayUrls = customRelayUrls
        self.accessKey = accessKey
    }
}

/// 顶层应用路由状态，统一驱动主控台、设备详情、全屏沉浸远控及独立全屏专业工具页。
public enum StandaloneToolKind: String, Equatable, Hashable, Sendable {
    case fileTransfer
    case portForward
}

/// 专业工具（文件传输、端口映射）的目标寻址载荷，支持复用活跃会话句柄或免视频轻量直连。
public struct ToolLaunchTarget: Equatable, Hashable, Sendable {
    public var activeSessionHandle: Int64?
    public var ticketOrEndpoint: String
    public var deviceId: String?
    public var deviceName: String
    public var deviceOs: DeviceOsKind
    public var directAddrs: [String]
    public var relayUrl: String?
    public var authKind: ConnectionAuthKind
    public var credential: String

    public init(
        activeSessionHandle: Int64? = nil,
        ticketOrEndpoint: String,
        deviceId: String? = nil,
        deviceName: String = "远端电脑",
        deviceOs: DeviceOsKind = .windows,
        directAddrs: [String] = [],
        relayUrl: String? = nil,
        authKind: ConnectionAuthKind = .trustedPeer,
        credential: String = ""
    ) {
        self.activeSessionHandle = activeSessionHandle
        self.ticketOrEndpoint = ticketOrEndpoint
        self.deviceId = deviceId
        self.deviceName = deviceName
        self.deviceOs = deviceOs
        self.directAddrs = directAddrs
        self.relayUrl = relayUrl
        self.authKind = authKind
        self.credential = credential
    }

    /// 用于会话内工具抽屉判重复用的稳定目标标识（忽略端点 ID 大小写）。
    public var reuseIdentityKey: String {
        let endpointKey = ticketOrEndpoint.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let handleKey = activeSessionHandle.map(String.init) ?? "standalone"
        return "\(handleKey)::\(endpointKey)"
    }

    /// 从设备卡片构造工具连接目标（统一经 `ConnectionAuthKind.resolve` 清洗凭据并识别 PIN/固定密码/受信任节点）。
    public static func fromDevice(
        _ device: DeviceItem,
        activeSessionHandle: Int64? = nil,
        credential: String = ""
    ) -> ToolLaunchTarget {
        let resolvedAuth = ConnectionAuthKind.resolve(
            sameAccountTrusted: device.sameAccountTrusted,
            rawCredential: credential
        )
        return ToolLaunchTarget(
            activeSessionHandle: activeSessionHandle,
            ticketOrEndpoint: device.endpointId,
            deviceId: device.deviceId,
            deviceName: device.name,
            deviceOs: device.os,
            directAddrs: device.lanAddresses,
            relayUrl: device.relayUrl,
            authKind: resolvedAuth.kind,
            credential: resolvedAuth.normalizedCredential
        )
    }
}

/// 应用顶层展示路由。
public enum NnDeskAppRoute: Equatable, Sendable {
    case console
    case deviceDetail(deviceId: String)
    case remoteSession
    case standaloneTool(kind: StandaloneToolKind, target: ToolLaunchTarget)
}

/// 全局实心吐司提示条语义级别与消息模型。
public enum ToastStyle: String, Equatable, Sendable {
    case info
    case success
    case warning
    case error
}

public struct ToastBannerMessage: Identifiable, Equatable, Sendable {
    public let id: UUID
    public let text: String
    public let style: ToastStyle

    public init(id: UUID = UUID(), text: String, style: ToastStyle = .info) {
        self.id = id
        self.text = text
        self.style = style
    }
}

/// 共享内核运行时启动状态（严禁静默假后端兜底，失败时明确暴露错误与一键重试）。
public enum RuntimeBootstrapState: Equatable, Sendable {
    case initializing
    case ready(localEndpointId: String)
    case failed(message: String)

    public var isReady: Bool {
        if case .ready = self { return true }
        return false
    }
}
