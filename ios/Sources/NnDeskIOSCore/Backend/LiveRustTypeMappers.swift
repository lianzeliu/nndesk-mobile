// @author kongweiguang

import Foundation
import NnDeskMobileCore

/// Rust `NnDeskMobileCore` UniFFI 类型与 `NnDeskIOSCore` Swift 6 值模型的双向无损转换器。
enum LiveRustTypeMappers {
    /// 将 `MobileError` 或普通 `Error` 提取为干净、面向用户的中文错误说明（剥离反射枚举噪音）。
    static func describeError(_ error: any Error) -> String {
        if let mobileErr = error as? MobileError {
            switch mobileErr {
            case .InvalidArgument(let reason),
                 .AuthFailed(let reason),
                 .PermissionDenied(let reason),
                 .NotFound(let reason),
                 .Conflict(let reason),
                 .Network(let reason),
                 .Protocol(let reason),
                 .Storage(let reason),
                 .Media(let reason),
                 .Timeout(let reason),
                 .Cancelled(let reason),
                 .Unsupported(let reason),
                 .Internal(let reason):
                return reason
            }
        }
        return error.localizedDescription
    }

    static func toDeviceOs(_ os: MobileDeviceOs) -> DeviceOsKind {
        switch os {
        case .windows: .windows
        case .macOs: .macOS
        case .linux: .linux
        case .unknown: .unknown
        }
    }

    static func fromDeviceOs(_ os: DeviceOsKind) -> MobileDeviceOs {
        switch os {
        case .windows: .windows
        case .macOS: .macOs
        case .linux: .linux
        case .unknown: .unknown
        }
    }

    static func toDeviceStatus(_ st: MobileDeviceStatus) -> DeviceOnlineStatus {
        switch st {
        case .online: .online
        case .offline: .offline
        case .busy: .busy
        }
    }

    static func toDiscoveryOrigin(_ src: MobileDiscoverySource) -> DeviceDiscoveryOrigin {
        switch src {
        case .saved: .saved
        case .quickAssist: .quickAssist
        }
    }

    static func toDeviceItem(_ item: MobileDeviceItem) -> DeviceItem {
        DeviceItem(
            deviceId: item.deviceId,
            name: item.name,
            customAlias: item.customAlias,
            endpointId: item.endpointId,
            shortEndpointId: item.shortEndpointId,
            os: toDeviceOs(item.os),
            status: toDeviceStatus(item.status),
            discoverySource: toDiscoveryOrigin(item.discoverySource),
            favorite: item.favorite,
            lanAddresses: item.lanAddresses,
            relayUrl: item.relayUrl,
            hasWol: item.hasWol,
            wolMac: item.wolMac,
            wolBroadcast: item.wolBroadcast,
            wolPort: item.wolPort.map(Int.init),
            sameAccountTrusted: item.sameAccountTrusted,
            lastSeenUnixSecs: item.lastSeenUnixSecs
        )
    }

    static func toParsedAssist(_ p: MobileParsedAssistInput) -> ParsedAssistTicket {
        ParsedAssistTicket(
            valid: p.valid,
            normalizedTicket: p.normalizedTicket,
            endpointId: p.endpointId,
            deviceName: p.deviceName,
            os: toDeviceOs(p.os),
            directAddrs: p.directAddrs,
            relayUrl: p.relayUrl,
            extractedPin: p.extractedPin,
            errorMessage: p.errorMessage
        )
    }

    static func toRecentPeer(_ p: MobileRecentPeer) -> RecentPeerItem {
        RecentPeerItem(
            endpointId: p.endpointId,
            shortEndpointId: p.shortEndpointId,
            displayName: p.displayName,
            ticketOrId: p.ticketOrId,
            os: toDeviceOs(p.os),
            starred: p.starred,
            lastConnectedUnixSecs: p.lastConnectedUnixSecs
        )
    }

    static func toServerProbe(_ p: MobileServerProbe) -> ServerProbeSnapshot {
        ServerProbeSnapshot(
            latencyMs: Int(p.latencyMs),
            serverVersion: p.serverVersion,
            registrationMode: p.registrationMode,
            relayStatus: p.relayStatus,
            relayUrl: p.relayUrl,
            relayQuicPort: p.relayQuicPort.map(Int.init)
        )
    }

    static func toAccountSnapshot(_ a: MobileAccountSnapshot) -> AccountSnapshot {
        AccountSnapshot(
            signedIn: a.signedIn,
            username: a.username,
            serverUrl: a.serverUrl,
            syncSummary: a.syncSummary,
            syncedHostCount: Int(a.syncedHostCount),
            lastSyncedUnixSecs: a.lastSyncedUnixSecs,
            advertisedRelayUrl: a.advertisedRelayUrl,
            relayQuicPort: a.relayQuicPort.map(Int.init)
        )
    }

    static func toInteractionMode(_ m: MobileInteractionMode) -> SessionInteractionMode {
        switch m {
        case .mousePointer: .mousePointer
        case .directTouch: .directTouch
        case .touchScroll: .touchScroll
        case .viewOnly: .viewOnly
        }
    }

    static func fromInteractionMode(_ m: SessionInteractionMode) -> MobileInteractionMode {
        switch m {
        case .mousePointer: .mousePointer
        case .directTouch: .directTouch
        case .touchScroll: .touchScroll
        case .viewOnly: .viewOnly
        }
    }

    static func toQualityPreset(_ q: MobileQualityPreset) -> StreamQualityPreset {
        switch q {
        case .auto: .auto
        case .ultra: .ultra
        case .high: .high
        case .smooth: .smooth
        }
    }

    static func fromQualityPreset(_ q: StreamQualityPreset) -> MobileQualityPreset {
        switch q {
        case .auto: .auto
        case .ultra: .ultra
        case .high: .high
        case .smooth: .smooth
        }
    }

    static func fromAuthKind(_ k: ConnectionAuthKind) -> MobileAuthKind {
        switch k {
        case .temporaryPin: .temporaryPin
        case .unattendedPassword: .unattendedPassword
        case .trustedPeer: .trustedPeer
        }
    }

    static func toAppPreferences(_ s: MobileSettings, reduceMotion: Bool) -> AppPreferences {
        let theme: NnDeskThemeMode = switch s.themeMode {
        case .light: .light
        case .dark: .dark
        case .system: .system
        }
        let relay: RelayRoutingMode = .customServer
        return AppPreferences(
            deviceName: s.deviceName,
            themeMode: theme,
            reduceMotion: reduceMotion,
            defaultInteractionMode: toInteractionMode(s.defaultInteractionMode),
            defaultQualityPreset: toQualityPreset(s.defaultQualityPreset),
            defaultTargetFps: Int(s.defaultTargetFps),
            defaultLandscape: s.defaultLandscape,
            audioEnabled: s.audioEnabled,
            clipboardSyncEnabled: s.clipboardSyncEnabled,
            autoReadClipboardAssist: s.autoReadClipboardAssist,
            relayMode: relay,
            customRelayUrls: s.customRelayUrls,
            accessKey: s.accessKey
        )
    }

    static func fromAppPreferences(_ p: AppPreferences) -> MobileSettings {
        let theme: MobileThemeMode = switch p.themeMode {
        case .light: .light
        case .dark: .dark
        case .system: .system
        }
        let relay: MobileRelayMode = .customServer
        return MobileSettings(
            deviceName: p.deviceName,
            themeMode: theme,
            defaultInteractionMode: fromInteractionMode(p.defaultInteractionMode),
            defaultQualityPreset: fromQualityPreset(p.defaultQualityPreset),
            defaultTargetFps: Int32(p.defaultTargetFps),
            defaultLandscape: p.defaultLandscape,
            audioEnabled: p.audioEnabled,
            clipboardSyncEnabled: p.clipboardSyncEnabled,
            autoReadClipboardAssist: p.autoReadClipboardAssist,
            relayMode: relay,
            customRelayUrls: p.customRelayUrls,
            accessKey: p.accessKey
        )
    }

    static func fromConnectRequest(_ r: SessionConnectRequest) -> MobileConnectRequest {
        MobileConnectRequest(
            ticketOrEndpoint: r.ticketOrEndpoint,
            deviceId: r.deviceId,
            directAddrs: r.directAddrs,
            relayUrl: r.relayUrl,
            authKind: fromAuthKind(r.authKind),
            credential: r.credential,
            initialInteractionMode: fromInteractionMode(r.initialInteractionMode),
            qualityPreset: fromQualityPreset(r.qualityPreset),
            targetFps: r.targetFps,
            audioEnabled: r.audioEnabled,
            maxScreenFps: r.maxScreenFps
        )
    }

    static func fromToolTarget(_ t: ToolLaunchTarget) -> MobileToolTarget {
        MobileToolTarget(
            activeSessionHandle: t.activeSessionHandle,
            ticketOrEndpoint: t.ticketOrEndpoint,
            deviceId: t.deviceId,
            directAddrs: t.directAddrs,
            relayUrl: t.relayUrl,
            authKind: fromAuthKind(t.authKind),
            credential: t.credential
        )
    }

    static func toSessionSnapshot(_ s: MobileSessionSnapshot) -> SessionSnapshot {
        let phase: SessionPhaseKind = switch s.phase {
        case .idle: .idle
        case .connecting: .connecting
        case .authenticating: .authenticating
        case .negotiating: .negotiating
        case .streaming: .streaming
        case .reconnecting: .reconnecting
        case .disconnecting: .disconnecting
        case .closed: .closed
        case .failed: .failed
        }
        let path: TransportPathType = switch s.telemetry.pathKind {
        case .connecting: .connecting
        case .directLan: .directLan
        case .directWan: .directWan
        case .relay: .relay
        }
        let displays = s.displays.map { d in
            RemoteDisplayItem(
                id: d.id,
                name: d.name,
                modelName: d.modelName,
                width: d.width,
                height: d.height,
                refreshHz: d.refreshHz,
                isPrimary: d.isPrimary,
                isVirtual: d.isVirtual,
                dpiScalePercent: d.dpiScalePercent
            )
        }
        let c = s.capabilities
        let caps = HostCapabilitiesSnapshot(
            supportsPrivacyScreen: c.supportsPrivacyScreen,
            supportsHostMute: c.supportsHostMute,
            supportsVirtualDisplay: c.supportsVirtualDisplay,
            supportsCtrlAltDel: c.supportsCtrlAltDel,
            supportsSystemAudio: c.supportsSystemAudio,
            supportsClipboard: c.supportsClipboard,
            supportsMicPassthrough: c.supportsMicPassthrough,
            supportsDisplayScaleSwitch: c.supportsDisplayScaleSwitch,
            supportsMobileViewportFit: c.supportsMobileViewportFit,
            missingPermissions: c.missingPermissions
        )
        let t = s.telemetry
        let telemetry = SessionTelemetrySnapshot(
            pathKind: path,
            rttMs: t.rttMs,
            fps: t.fps,
            bitrateKbps: t.bitrateKbps,
            encodeMs: t.encodeMs,
            decodeMs: t.decodeMs,
            frameDelayMs: t.frameDelayMs,
            packetLossPct: t.packetLossPct,
            codecName: t.codecName,
            hwAccelerated: t.hwAccelerated,
            remoteAddr: t.remoteAddr,
            localAddr: t.localAddr,
            jitterMs: t.jitterMs,
            txBitrateKbps: t.txBitrateKbps,
            hostHwEncode: t.hostHwEncode,
            captureBackend: t.captureBackend
        )
        return SessionSnapshot(
            sessionId: s.sessionId,
            phase: phase,
            reconnectAttempt: s.reconnectAttempt,
            targetEndpoint: s.targetEndpoint,
            remoteHostName: s.remoteHostName,
            remoteOs: toDeviceOs(s.remoteOs),
            grantedFullControl: s.grantedFullControl,
            interactionMode: toInteractionMode(s.interactionMode),
            qualityPreset: toQualityPreset(s.qualityPreset),
            targetFps: s.targetFps,
            videoWidth: s.videoWidth,
            videoHeight: s.videoHeight,
            activeDisplayId: s.activeDisplayId,
            displays: displays,
            adaptiveDisplayEnabled: s.adaptiveDisplayEnabled,
            adaptiveVirtualDisplayId: s.adaptiveVirtualDisplayId,
            forceRelay: s.forceRelay,
            localAudioMuted: s.localAudioMuted,
            micPassthroughEnabled: s.micPassthroughEnabled,
            hostAudioMuted: s.hostAudioMuted,
            privacyCurtainEnabled: s.privacyCurtainEnabled,
            autoLockOnDisconnect: s.autoLockOnDisconnect,
            capabilities: caps,
            telemetry: telemetry,
            adjustmentReasons: s.adjustmentReasons,
            lastError: s.lastError,
            mobileWindowFitEnabled: s.mobileWindowFitEnabled,
            mobileWindowFitActive: s.mobileWindowFitActive,
            mobileWindowFitUserOverridden: s.mobileWindowFitUserOverridden,
            mobileWindowFitDetail: s.mobileWindowFitDetail,
            remoteFontZoomSteps: s.remoteFontZoomSteps
        )
    }

    static func toEncodedFrame(_ f: MobileEncodedVideoFrame) -> EncodedVideoFramePacket {
        let codec: EncodedVideoCodec = switch f.codec {
        case .h264: .h264
        case .hevc: .hevc
        case .av1: .av1
        }
        return EncodedVideoFramePacket(
            codec: codec,
            width: f.width,
            height: f.height,
            isKeyframe: f.isKeyframe,
            timestampUs: f.timestampUs,
            annexBData: f.annexBData,
            displayId: f.displayId,
            frameSeq: f.frameSeq,
            connectionGeneration: f.connectionGeneration
        )
    }
}
