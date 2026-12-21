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

/// 远端电脑「快速启动」已装桌面应用或用户自定义应用条目（支持 V2 英文名、运行态置顶与窗口标题检索）。
public struct RemoteAppItem: Identifiable, Equatable, Hashable, Codable, Sendable {
    public var name: String
    public var executablePath: String
    public var iconKey: String?
    public var args: [String]
    public var isCustom: Bool
    public var englishName: String?
    public var isRunning: Bool
    public var windowTitles: [String]

    public var id: String { stableKey }

    /// 忽略首尾空白与大小写的稳定去重键。
    public var stableKey: String {
        executablePath.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    }

    /// 实时推断对应的 10 类主题色彩与矢量图标类别。
    public var category: RemoteAppCategory {
        let combinedName = if let en = englishName, !en.isEmpty { "\(name) \(en)" } else { name }
        return Self.classify(iconKey: iconKey, name: combinedName, executablePath: executablePath)
    }

    public init(
        name: String,
        executablePath: String,
        iconKey: String? = nil,
        args: [String] = [],
        isCustom: Bool = false,
        englishName: String? = nil,
        isRunning: Bool = false,
        windowTitles: [String] = []
    ) {
        self.name = name
        self.executablePath = executablePath
        self.iconKey = iconKey
        self.args = args
        self.isCustom = isCustom
        self.englishName = englishName
        self.isRunning = isRunning
        self.windowTitles = windowTitles
    }

    private enum CodingKeys: String, CodingKey {
        case name, executablePath, iconKey, args, isCustom, englishName, isRunning, windowTitles
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.name = try c.decode(String.self, forKey: .name)
        self.executablePath = try c.decode(String.self, forKey: .executablePath)
        self.iconKey = try c.decodeIfPresent(String.self, forKey: .iconKey)
        self.args = try c.decodeIfPresent([String].self, forKey: .args) ?? []
        self.isCustom = try c.decodeIfPresent(Bool.self, forKey: .isCustom) ?? false
        self.englishName = try c.decodeIfPresent(String.self, forKey: .englishName)
        self.isRunning = try c.decodeIfPresent(Bool.self, forKey: .isRunning) ?? false
        self.windowTitles = try c.decodeIfPresent([String].self, forKey: .windowTitles) ?? []
    }

    /// 依据 `iconKey`、显示名称与可执行文件名推导应用视觉分类（纯函数零外部依赖，1:1 对齐 Android `classifyRemoteApp`）。
    public static func classify(iconKey: String?, name: String, executablePath: String) -> RemoteAppCategory {
        let keyPart = iconKey?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() ?? ""
        let fileTail = executablePath
            .split(whereSeparator: { $0 == "\\" || $0 == "/" })
            .last
            .map(String.init)?
            .lowercased() ?? ""
        let haystack = "\(keyPart) \(name.lowercased()) \(fileTail)"

        func matches(_ keywords: [String]) -> Bool {
            keywords.contains { haystack.contains($0) }
        }

        if matches(["browser", "edge", "msedge", "chrome", "firefox", "brave", "safari", "arc", "浏览器"]) {
            return .browser
        }
        if matches(["terminal", "pwsh", "powershell", "cmd", "wt.exe", "iterm", "wezterm", "alacritty", "bash", "终端", "命令提示符"]) {
            return .shell
        }
        if matches(["code", "vscode", "idea", "studio", "clion", "rustrover", "pycharm", "cursor", "zed", "nvim", "git", "docker", "xcode"]) {
            return .codeIde
        }
        if matches(["game", "steam", "epic", "battle.net", "riot", "wegame", "minecraft", "genshin", "naraka", "warcraft", "mumu", "模拟器", "游戏", "uu"]) {
            return .game
        }
        if matches(["explorer", "finder", "nautilus", "dolphin", "everything", "7z", "winrar", "资源管理器", "文件"]) {
            return .fileExplorer
        }
        if matches(["office", "word", "winword", "excel", "powerpnt", "wps", "notion", "obsidian", "acrobat", "notepad", "记事本", "文档", "表格"]) {
            return .officeDoc
        }
        if matches(["media", "vlc", "potplayer", "spotify", "music", "obs", "photoshop", "premiere", "blender", "figma", "音乐", "视频", "剪映"]) {
            return .mediaCreative
        }
        if matches(["chat", "wechat", "weixin", "qq", "feishu", "lark", "dingtalk", "slack", "discord", "telegram", "微信", "飞书", "钉钉"]) {
            return .chatSocial
        }
        if matches(["system", "taskmgr", "regedit", "control", "mmc", "settings", "calc", "mspaint", "charmap", "snipping", "任务管理器", "设置", "计算器", "画图"]) {
            return .systemTool
        }
        return .genericApp
    }
}

/// 设备详情页单台电脑「快速启动」应用区块加载与合并状态。
public struct DeviceAppsState: Equatable, Sendable {
    public var loading: Bool
    public var hasLoadedOnce: Bool
    public var remoteApps: [RemoteAppItem]
    public var customApps: [RemoteAppItem]
    public var launchingAppKey: String?
    public var errorMessage: String?

    /// 旧请求完成后再消费上线事件，首次失败留给手动重试。
    public func needsAutomaticRefresh(reconnected: Bool) -> Bool {
        !loading && (reconnected || (!hasLoadedOnce && errorMessage == nil))
    }

    public init(
        loading: Bool = false,
        hasLoadedOnce: Bool = false,
        remoteApps: [RemoteAppItem] = [],
        customApps: [RemoteAppItem] = [],
        launchingAppKey: String? = nil,
        errorMessage: String? = nil
    ) {
        self.loading = loading
        self.hasLoadedOnce = hasLoadedOnce
        self.remoteApps = remoteApps
        self.customApps = customApps
        self.launchingAppKey = launchingAppKey
        self.errorMessage = errorMessage
    }

    /// 合并自定义启动项与远端枚举项：按 `stableKey` 去重、继承远端实时运行态，并**稳定将运行中应用（`isRunning == true`）置顶**。
    public var mergedApps: [RemoteAppItem] {
        var remoteByKey: [String: RemoteAppItem] = [:]
        for item in remoteApps where remoteByKey[item.stableKey] == nil {
            remoteByKey[item.stableKey] = item
        }

        var seen = Set<String>()
        var combined: [RemoteAppItem] = []
        combined.reserveCapacity(customApps.count + remoteApps.count)

        for var custom in customApps where seen.insert(custom.stableKey).inserted {
            if let matchedRemote = remoteByKey[custom.stableKey] {
                custom.isRunning = custom.isRunning || matchedRemote.isRunning
                if custom.englishName == nil { custom.englishName = matchedRemote.englishName }
                if custom.windowTitles.isEmpty { custom.windowTitles = matchedRemote.windowTitles }
            }
            combined.append(custom)
        }
        for item in remoteApps where seen.insert(item.stableKey).inserted {
            combined.append(item)
        }

        let running = combined.filter(\.isRunning)
        let nonRunning = combined.filter { !$0.isRunning }
        return running + nonRunning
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
