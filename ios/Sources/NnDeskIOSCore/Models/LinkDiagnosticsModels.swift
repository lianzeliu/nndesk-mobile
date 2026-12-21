// @author kongweiguang

import Foundation

/// 8 分支白话链路归因根因枚举（1:1 映射 `MobileLinkRootCause`）。
public enum LinkRootCauseKind: String, Equatable, Hashable, Sendable {
    case directHealthy
    case sameLanMissed
    case localTunHijack
    case remoteTunHijack
    case ipv6FirewallBlocked
    case udpBlocked
    case bothSymmetricNat
    case singleSymmetricNat
    case cgnatWithoutIpv6
}

/// 链路诊断健康等级（驱动 UI 状态徽标语义色：`success` / `warning` / `danger`）。
public enum DiagHealthLevelKind: String, Equatable, Hashable, Sendable {
    case good
    case warning
    case critical
}

/// 实时链路传输质量判词。
public enum LinkQualityVerdictKind: String, Equatable, Hashable, Sendable {
    case good
    case severeJitterOrLoss
    case highLatency
    case lowBandwidth

    public var labelZh: String {
        switch self {
        case .good: "传输流畅"
        case .severeJitterOrLoss: "抖动/丢包明显"
        case .highLatency: "往返延迟偏高"
        case .lowBandwidth: "可用带宽受限"
        }
    }
}

/// 诊断探测实测路径模式。
public enum LinkPathModeKind: String, Equatable, Hashable, Sendable {
    case lan
    case directIpv4
    case directIpv6
    case relay
    case unknown

    public var badgeText: String {
        switch self {
        case .lan: "局域网直连"
        case .directIpv4: "IPv4 P2P 直连"
        case .directIpv6: "IPv6 P2P 直连"
        case .relay: "加密中继转发"
        case .unknown: "本机环境体检"
        }
    }
}

/// NAT 拓扑类型。
public enum NatTopologyKindModel: String, Equatable, Hashable, Sendable {
    case cone
    case symmetric
    case udpBlocked
    case unknown
}

/// 单端（本机或被控端）网络与采集硬件环境快照。
public struct PeerNetEnvModel: Equatable, Hashable, Sendable {
    public var natKind: NatTopologyKindModel
    public var natLabelZh: String
    public var hasGlobalIpv6: Bool
    public var tunInterface: String?
    public var proxyDetected: Bool
    public var hwEncode: Bool
    public var captureBackend: String
    public var missingPermissions: [String]

    public init(
        natKind: NatTopologyKindModel = .unknown,
        natLabelZh: String = "未知",
        hasGlobalIpv6: Bool = false,
        tunInterface: String? = nil,
        proxyDetected: Bool = false,
        hwEncode: Bool = true,
        captureBackend: String = "",
        missingPermissions: [String] = []
    ) {
        self.natKind = natKind
        self.natLabelZh = natLabelZh
        self.hasGlobalIpv6 = hasGlobalIpv6
        self.tunInterface = tunInterface
        self.proxyDetected = proxyDetected
        self.hwEncode = hwEncode
        self.captureBackend = captureBackend
        self.missingPermissions = missingPermissions
    }
}

/// 代理分流直连规则目标客户端类型。
public enum ProxyRuleFlavorKind: String, CaseIterable, Equatable, Hashable, Sendable {
    case clashMihomo
    case surge
    case singBox

    public var displayTitle: String {
        switch self {
        case .clashMihomo: "Clash / Mihomo"
        case .surge: "Surge"
        case .singBox: "sing-box"
        }
    }
}

/// AI 排障提示词目标角色类型。
public enum AiTroubleshootPromptRole: String, CaseIterable, Equatable, Hashable, Sendable {
    case agent
    case chat

    public var displayTitle: String {
        switch self {
        case .agent: "Agent 改配"
        case .chat: "对话 AI"
        }
    }
}

/// 无感白话链路诊断完整报告（承载 8 分支白话结论、双端网络特征、三套代理直连规则与双角色 AI 排障提示词）。
public struct LinkDiagnosisSnapshot: Equatable, Hashable, Sendable {
    public var cause: LinkRootCauseKind
    public var level: DiagHealthLevelKind
    public var qualityVerdict: LinkQualityVerdictKind
    public var headline: String
    public var detail: String
    public var suggestGuides: Bool
    public var pathMode: LinkPathModeKind
    public var remoteAddr: String?
    public var localAddr: String?
    public var rttAvgMs: Int32
    public var rttMinMs: Int32
    public var rttMaxMs: Int32
    public var jitterMs: Int32
    public var uplinkMbps: Float
    public var downlinkMbps: Float
    public var lossPercent: Float
    public var localEnv: PeerNetEnvModel
    public var remoteEnv: PeerNetEnvModel
    public var clashMihomoRules: String
    public var clashFakeIpFilter: String
    public var surgeRules: String
    public var singBoxRules: String
    public var aiAgentPrompt: String
    public var aiChatPrompt: String

    public init(
        cause: LinkRootCauseKind = .directHealthy,
        level: DiagHealthLevelKind = .good,
        qualityVerdict: LinkQualityVerdictKind = .good,
        headline: String = "",
        detail: String = "",
        suggestGuides: Bool = false,
        pathMode: LinkPathModeKind = .unknown,
        remoteAddr: String? = nil,
        localAddr: String? = nil,
        rttAvgMs: Int32 = 0,
        rttMinMs: Int32 = 0,
        rttMaxMs: Int32 = 0,
        jitterMs: Int32 = 0,
        uplinkMbps: Float = 0,
        downlinkMbps: Float = 0,
        lossPercent: Float = 0,
        localEnv: PeerNetEnvModel = PeerNetEnvModel(),
        remoteEnv: PeerNetEnvModel = PeerNetEnvModel(),
        clashMihomoRules: String = "",
        clashFakeIpFilter: String = "",
        surgeRules: String = "",
        singBoxRules: String = "",
        aiAgentPrompt: String = "",
        aiChatPrompt: String = ""
    ) {
        self.cause = cause
        self.level = level
        self.qualityVerdict = qualityVerdict
        self.headline = headline
        self.detail = detail
        self.suggestGuides = suggestGuides
        self.pathMode = pathMode
        self.remoteAddr = remoteAddr
        self.localAddr = localAddr
        self.rttAvgMs = rttAvgMs
        self.rttMinMs = rttMinMs
        self.rttMaxMs = rttMaxMs
        self.jitterMs = jitterMs
        self.uplinkMbps = uplinkMbps
        self.downlinkMbps = downlinkMbps
        self.lossPercent = lossPercent
        self.localEnv = localEnv
        self.remoteEnv = remoteEnv
        self.clashMihomoRules = clashMihomoRules
        self.clashFakeIpFilter = clashFakeIpFilter
        self.surgeRules = surgeRules
        self.singBoxRules = singBoxRules
        self.aiAgentPrompt = aiAgentPrompt
        self.aiChatPrompt = aiChatPrompt
    }

    /// 按用户选中的代理客户端类型提取完整 `DIRECT` + `fake-ip-filter` 规则文本（幂等拼接 `clashFakeIpFilter`，防 Fake-IP 模式失效）。
    public func proxyRulesText(for flavor: ProxyRuleFlavorKind) -> String {
        switch flavor {
        case .clashMihomo:
            let base = clashMihomoRules.trimmingCharacters(in: .whitespacesAndNewlines)
            let filter = clashFakeIpFilter.trimmingCharacters(in: .newlines)
            guard !filter.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                  !base.contains("fake-ip-filter")
            else {
                return base
            }
            let normalizedFilter = filter.contains("fake-ip-filter")
                ? filter
                : "# 追加到 dns.fake-ip-filter，避免 Fake-IP（198.18.0.0/15）污染打洞地址\ndns:\n  fake-ip-filter:\n\(filter)"
            return base.isEmpty ? normalizedFilter : "\(base)\n\(normalizedFilter)"
        case .surge:
            return surgeRules.trimmingCharacters(in: .whitespacesAndNewlines)
        case .singBox:
            return singBoxRules.trimmingCharacters(in: .whitespacesAndNewlines)
        }
    }

    /// 按目标 AI 角色提取排障提示词文本。
    public func aiPromptText(for role: AiTroubleshootPromptRole) -> String {
        switch role {
        case .agent: aiAgentPrompt
        case .chat: aiChatPrompt
        }
    }
}

/// 远控会话中断/失败卡片的可操作诊断展示模型。
public struct SessionFailurePresentation: Equatable, Sendable {
    public let isLockScreenOrAccessDenied: Bool
    public let symbolName: String
    public let title: String
    public let message: String
    public let detail: String?

    public init(
        isLockScreenOrAccessDenied: Bool,
        symbolName: String,
        title: String,
        message: String,
        detail: String?
    ) {
        self.isLockScreenOrAccessDenied = isLockScreenOrAccessDenied
        self.symbolName = symbolName
        self.title = title
        self.message = message
        self.detail = detail
    }

    public static func from(lastError: String?) -> SessionFailurePresentation {
        let trimmed = lastError?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let lower = trimmed.lowercased()
        let isAccessDenied = lower.contains("0x80070005")
            || lower.contains("e_accessdenied")
            || lower.contains("dxgi_error_access_denied")
            || lower.contains("access is denied")
            || lower.contains("access denied")
            || lower.contains("secure desktop")
            || trimmed.contains("锁屏")
            || trimmed.contains("安全桌面")
            || trimmed.contains("权限不足")
            || lower.contains("uac")
            || lower.contains("uipi")

        if isAccessDenied {
            return SessionFailurePresentation(
                isLockScreenOrAccessDenied: true,
                symbolName: "lock.shield.fill",
                title: "远端处于锁屏或受保护桌面",
                message: "被控端当前位于 Windows 锁屏、UAC 提权或安全桌面，普通用户权限无法采集画面。请先解锁远端电脑，或在被控端开启「后台系统服务」后点击重新连接。",
                detail: trimmed.isEmpty ? nil : trimmed
            )
        }

        return SessionFailurePresentation(
            isLockScreenOrAccessDenied: false,
            symbolName: "wifi.exclamationmark",
            title: "远控会话已断开",
            message: trimmed.isEmpty
                ? "远端主机未响应或网络不可达，请检查设备在线状态后重试。"
                : trimmed,
            detail: nil
        )
    }
}

/// 建立远程桌面会话请求参数。
public struct SessionConnectRequest: Equatable, Sendable {
    public var ticketOrEndpoint: String
    public var deviceId: String?
    public var deviceName: String
    public var directAddrs: [String]
    public var relayUrl: String?
    public var authKind: ConnectionAuthKind
    public var credential: String
    public var initialInteractionMode: SessionInteractionMode
    public var qualityPreset: StreamQualityPreset
    public var targetFps: Int32
    public var audioEnabled: Bool
    public var maxScreenFps: Int32

    public init(
        ticketOrEndpoint: String,
        deviceId: String? = nil,
        deviceName: String = "远端电脑",
        directAddrs: [String] = [],
        relayUrl: String? = nil,
        authKind: ConnectionAuthKind = .trustedPeer,
        credential: String = "",
        initialInteractionMode: SessionInteractionMode = .mousePointer,
        qualityPreset: StreamQualityPreset = .auto,
        targetFps: Int32 = 60,
        audioEnabled: Bool = true,
        maxScreenFps: Int32 = 120
    ) {
        self.ticketOrEndpoint = ticketOrEndpoint
        self.deviceId = deviceId
        self.deviceName = deviceName
        self.directAddrs = directAddrs
        self.relayUrl = relayUrl
        self.authKind = authKind
        self.credential = credential
        self.initialInteractionMode = initialInteractionMode
        self.qualityPreset = qualityPreset
        self.targetFps = targetFps
        self.audioEnabled = audioEnabled
        self.maxScreenFps = maxScreenFps
    }
}
