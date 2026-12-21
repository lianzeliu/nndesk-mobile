// @author kongweiguang

import Foundation

/// 主控台底部三栏导航枚举。
public enum ConsoleTab: String, CaseIterable, Identifiable, Sendable {
    case devices
    case remoteAssist
    case profile

    public var id: String { rawValue }

    /// 底部栏中文标签。
    public var title: String {
        switch self {
        case .devices: "设备"
        case .remoteAssist: "远程协助"
        case .profile: "我的"
        }
    }
}

/// 受控电脑操作系统类型。
public enum DeviceOsKind: String, CaseIterable, Codable, Sendable {
    case windows
    case macOS
    case linux
    case unknown

    /// 是否为 macOS 主机（用于将虚拟键盘 `Win / Alt / Ctrl+C` 自动切换为 `Cmd / Opt / Cmd+C`）。
    public var isMacOS: Bool { self == .macOS }
}

/// 受控电脑在线状态。
public enum DeviceOnlineStatus: String, Codable, Sendable {
    case online
    case offline
    case busy

    public var isOnline: Bool { self == .online || self == .busy }
}

/// 设备发现或归属来源。
public enum DeviceDiscoveryOrigin: String, Codable, Sendable {
    case saved
    case quickAssist
}

/// 远控会话四态操控模式（顺序即控制中心分段条顺序，与 Rust UniFFI `MobileInteractionMode` 及 Android 1:1 对齐）。
public enum SessionInteractionMode: String, CaseIterable, Codable, Sendable {
    case mousePointer
    case directTouch
    case touchScroll
    case viewOnly

    public var displayTitle: String {
        switch self {
        case .mousePointer: "鼠标指针"
        case .directTouch: "触屏直点"
        case .touchScroll: "单指滚屏"
        case .viewOnly: "观看模式"
        }
    }

    /// 控制中心 `336pt` 抽屉四档分段条专用二字精炼标签（`1.5x` 动态字号下仍零折行、零省略）。
    public var compactTitle: String {
        switch self {
        case .mousePointer: "指针"
        case .directTouch: "触屏"
        case .touchScroll: "滚屏"
        case .viewOnly: "观看"
        }
    }

    /// 点击 / 长按 / 拖拽是否作用于手指触点的绝对坐标（否则作用于当前本地光标热点）。
    public var usesAbsoluteTouchTarget: Bool {
        self == .directTouch || self == .touchScroll
    }
}

/// 视频流画质预设档位。
public enum StreamQualityPreset: String, CaseIterable, Codable, Sendable {
    case auto
    case ultra
    case high
    case smooth

    public var displayTitle: String {
        switch self {
        case .auto: "自动"
        case .ultra: "原画"
        case .high: "超清"
        case .smooth: "流畅"
        }
    }
}

/// 中继传输策略：仅经自建服务器中继（直连优先，失败回退自建服中继）。
public enum RelayRoutingMode: String, CaseIterable, Codable, Sendable {
    case customServer

    public var displayTitle: String {
        switch self {
        case .customServer: "自建服务器中继"
        }
    }

    /// 旧存档中的已下线策略值一律回退为自建服务器中继，避免解码失败丢设置。
    public init(from decoder: any Decoder) throws {
        let raw = try decoder.singleValueContainer().decode(String.self)
        self = RelayRoutingMode(rawValue: raw) ?? .customServer
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(rawValue)
    }
}

/// 远控或工具连接鉴权类型。
public enum ConnectionAuthKind: String, Codable, Sendable {
    case temporaryPin
    case unattendedPassword
    case trustedPeer

    /// 统一清洗用户输入凭据并判定鉴权类型：
    /// - 同账号受信任电脑直接走 `.trustedPeer` 免密直连；
    /// - 非同账号场景下剔除空白与 `-`，若还原后恰为 6 位纯数字（如 `"847 291"` -> `"847291"`）则识别为 `.temporaryPin`；
    /// - 其余非空凭据识别为 `.unattendedPassword`（保留密码内部合法连字符，仅去除首尾空白）。
    public static func resolve(
        sameAccountTrusted: Bool,
        rawCredential: String
    ) -> (kind: ConnectionAuthKind, normalizedCredential: String) {
        if sameAccountTrusted {
            return (.trustedPeer, "")
        }
        let trimmed = rawCredential.trimmingCharacters(in: .whitespacesAndNewlines)
        let compactPin = trimmed.filter { !$0.isWhitespace && $0 != "-" }
        if compactPin.count == 6 && compactPin.allSatisfy(\.isNumber) {
            return (.temporaryPin, compactPin)
        }
        if !trimmed.isEmpty {
            return (.unattendedPassword, trimmed)
        }
        return (.temporaryPin, "")
    }
}

/// 主控台统一设备卡片视图模型。
public struct DeviceItem: Identifiable, Equatable, Hashable, Sendable {
    public let deviceId: String
    public var name: String
    /// 自定义 ID（alias，如 `666`），未设置时为 `nil`；卡片在电脑名下显示。
    public var customAlias: String?
    public let endpointId: String
    public let shortEndpointId: String
    public let os: DeviceOsKind
    public var status: DeviceOnlineStatus
    public let discoverySource: DeviceDiscoveryOrigin
    public var favorite: Bool
    public var lanAddresses: [String]
    public var relayUrl: String?
    public var hasWol: Bool
    public var wolMac: String?
    public var wolBroadcast: String?
    public var wolPort: Int?
    public var sameAccountTrusted: Bool
    public var lastSeenUnixSecs: Int64?

    public var id: String { deviceId }

    public init(
        deviceId: String,
        name: String,
        customAlias: String? = nil,
        endpointId: String,
        shortEndpointId: String,
        os: DeviceOsKind = .windows,
        status: DeviceOnlineStatus = .offline,
        discoverySource: DeviceDiscoveryOrigin = .saved,
        favorite: Bool = false,
        lanAddresses: [String] = [],
        relayUrl: String? = nil,
        hasWol: Bool = false,
        wolMac: String? = nil,
        wolBroadcast: String? = nil,
        wolPort: Int? = nil,
        sameAccountTrusted: Bool = false,
        lastSeenUnixSecs: Int64? = nil
    ) {
        self.deviceId = deviceId
        self.name = name
        self.customAlias = customAlias
        self.endpointId = endpointId
        self.shortEndpointId = shortEndpointId
        self.os = os
        self.status = status
        self.discoverySource = discoverySource
        self.favorite = favorite
        self.lanAddresses = lanAddresses
        self.relayUrl = relayUrl
        self.hasWol = hasWol
        self.wolMac = wolMac
        self.wolBroadcast = wolBroadcast
        self.wolPort = wolPort
        self.sameAccountTrusted = sameAccountTrusted
        self.lastSeenUnixSecs = lastSeenUnixSecs
    }
}

/// 「远程协助」输入或粘贴口令解析结果。
public struct ParsedAssistTicket: Equatable, Sendable {
    public var valid: Bool
    public var normalizedTicket: String?
    public var endpointId: String?
    public var deviceName: String?
    public var os: DeviceOsKind
    public var directAddrs: [String]
    public var relayUrl: String?
    public var extractedPin: String?
    public var errorMessage: String?

    public init(
        valid: Bool = false,
        normalizedTicket: String? = nil,
        endpointId: String? = nil,
        deviceName: String? = nil,
        os: DeviceOsKind = .unknown,
        directAddrs: [String] = [],
        relayUrl: String? = nil,
        extractedPin: String? = nil,
        errorMessage: String? = nil
    ) {
        self.valid = valid
        self.normalizedTicket = normalizedTicket
        self.endpointId = endpointId
        self.deviceName = deviceName
        self.os = os
        self.directAddrs = directAddrs
        self.relayUrl = relayUrl
        self.extractedPin = extractedPin
        self.errorMessage = errorMessage
    }
}

/// 最近连接快捷胶囊条目。
public struct RecentPeerItem: Identifiable, Equatable, Hashable, Sendable {
    public let endpointId: String
    public let shortEndpointId: String
    public var displayName: String
    public var ticketOrId: String
    public var os: DeviceOsKind
    public var starred: Bool
    public var lastConnectedUnixSecs: Int64

    public var id: String { endpointId }

    public init(
        endpointId: String,
        shortEndpointId: String,
        displayName: String,
        ticketOrId: String,
        os: DeviceOsKind = .windows,
        starred: Bool = false,
        lastConnectedUnixSecs: Int64 = 0
    ) {
        self.endpointId = endpointId
        self.shortEndpointId = shortEndpointId
        self.displayName = displayName
        self.ticketOrId = ticketOrId
        self.os = os
        self.starred = starred
        self.lastConnectedUnixSecs = lastConnectedUnixSecs
    }
}
