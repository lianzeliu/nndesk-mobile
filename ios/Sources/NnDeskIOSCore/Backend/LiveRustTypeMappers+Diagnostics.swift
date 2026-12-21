// @author kongweiguang

import Foundation
import NnDeskMobileCore

extension LiveRustTypeMappers {
    static func toNatTopologyKind(_ kind: MobileNatTopologyKind) -> NatTopologyKindModel {
        switch kind {
        case .cone: .cone
        case .symmetric: .symmetric
        case .udpBlocked: .udpBlocked
        case .unknown: .unknown
        }
    }

    static func toPeerNetEnv(_ env: MobilePeerNetEnv) -> PeerNetEnvModel {
        PeerNetEnvModel(
            natKind: toNatTopologyKind(env.natKind),
            natLabelZh: env.natLabelZh,
            hasGlobalIpv6: env.hasGlobalIpv6,
            tunInterface: env.tunInterface,
            proxyDetected: env.proxyDetected,
            hwEncode: env.hwEncode,
            captureBackend: env.captureBackend,
            missingPermissions: env.missingPermissions
        )
    }

    static func toLinkRootCause(_ cause: MobileLinkRootCause) -> LinkRootCauseKind {
        switch cause {
        case .directHealthy: .directHealthy
        case .sameLanMissed: .sameLanMissed
        case .localTunHijack: .localTunHijack
        case .remoteTunHijack: .remoteTunHijack
        case .ipv6FirewallBlocked: .ipv6FirewallBlocked
        case .udpBlocked: .udpBlocked
        case .bothSymmetricNat: .bothSymmetricNat
        case .singleSymmetricNat: .singleSymmetricNat
        case .cgnatWithoutIpv6: .cgnatWithoutIpv6
        }
    }

    static func toDiagHealthLevel(_ level: MobileDiagHealthLevel) -> DiagHealthLevelKind {
        switch level {
        case .good: .good
        case .warning: .warning
        case .critical: .critical
        }
    }

    static func toLinkQualityVerdict(_ verdict: MobileLinkQualityVerdict) -> LinkQualityVerdictKind {
        switch verdict {
        case .good: .good
        case .severeJitterOrLoss: .severeJitterOrLoss
        case .highLatency: .highLatency
        case .lowBandwidth: .lowBandwidth
        }
    }

    static func toLinkPathMode(_ mode: MobileLinkPathMode) -> LinkPathModeKind {
        switch mode {
        case .lan: .lan
        case .directIpv4: .directIpv4
        case .directIpv6: .directIpv6
        case .relay: .relay
        case .unknown: .unknown
        }
    }

    static func toLinkDiagnosis(_ d: MobileLinkDiagnosis) -> LinkDiagnosisSnapshot {
        LinkDiagnosisSnapshot(
            cause: toLinkRootCause(d.cause),
            level: toDiagHealthLevel(d.level),
            qualityVerdict: toLinkQualityVerdict(d.qualityVerdict),
            headline: d.headline,
            detail: d.detail,
            suggestGuides: d.suggestGuides,
            pathMode: toLinkPathMode(d.pathMode),
            remoteAddr: d.remoteAddr,
            localAddr: d.localAddr,
            rttAvgMs: d.rttAvgMs,
            rttMinMs: d.rttMinMs,
            rttMaxMs: d.rttMaxMs,
            jitterMs: d.jitterMs,
            uplinkMbps: d.uplinkMbps,
            downlinkMbps: d.downlinkMbps,
            lossPercent: d.lossPercent,
            localEnv: toPeerNetEnv(d.localEnv),
            remoteEnv: toPeerNetEnv(d.remoteEnv),
            clashMihomoRules: d.clashMihomoRules,
            clashFakeIpFilter: d.clashFakeIpFilter,
            surgeRules: d.surgeRules,
            singBoxRules: d.singBoxRules,
            aiAgentPrompt: d.aiAgentPrompt,
            aiChatPrompt: d.aiChatPrompt
        )
    }
}

/// 纯 Rust 20,924 字拼音/首字母/多音字/窗口标题联合检索门面（完整保留 `RemoteAppItem.isCustom` 并保持运行中置顶）。
public enum RemoteAppSearchFilter {
    /// 按查询词过滤快速启动应用列表：空查询直接返回运行中置顶的原列表；非空查询委托 `filterRemoteAppsQuery` 精确检索。
    public static func filter(_ apps: [RemoteAppItem], query: String) -> [RemoteAppItem] {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !apps.isEmpty else { return [] }
        if trimmed.isEmpty {
            return pinRunningFirst(apps)
        }

        var originalByKey: [String: RemoteAppItem] = [:]
        for item in apps where originalByKey[item.stableKey] == nil {
            originalByKey[item.stableKey] = item
        }

        let rustMatched = filterRemoteAppsQuery(
            apps: apps.map(LiveRustTypeMappers.fromRemoteAppItem),
            query: trimmed
        )
        let mapped: [RemoteAppItem] = rustMatched.map { rustItem in
            var converted = LiveRustTypeMappers.toRemoteAppItem(rustItem)
            if let orig = originalByKey[converted.stableKey] {
                converted.isCustom = orig.isCustom
            }
            return converted
        }
        return pinRunningFirst(mapped)
    }

    private static func pinRunningFirst(_ items: [RemoteAppItem]) -> [RemoteAppItem] {
        let running = items.filter(\.isRunning)
        let idle = items.filter { !$0.isRunning }
        return running + idle
    }
}
