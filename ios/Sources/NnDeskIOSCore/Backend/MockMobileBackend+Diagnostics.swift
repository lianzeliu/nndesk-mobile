// @author kongweiguang

import Foundation

// MARK: - Mock 单窗就地自适应、字号缩放、应用目录 V2 与白话链路诊断扩展

extension MockRemoteSessionClient {
    public func setMobileWindowFit(
        enabled: Bool,
        canvasWidthPt: Int32,
        canvasHeightPt: Int32,
        devicePixelRatioX100: Int32,
        isTablet: Bool
    ) async throws {
        let snap = lock.withLock {
            lastWindowFitParams = (enabled, canvasWidthPt, canvasHeightPt, devicePixelRatioX100, isTablet)
            windowFitCallHistory.append((enabled, canvasWidthPt, canvasHeightPt))
            currentSnapshot.mobileWindowFitEnabled = enabled
            currentSnapshot.mobileWindowFitActive = enabled
            currentSnapshot.mobileWindowFitUserOverridden = false
            return currentSnapshot
        }
        callbacks.onSnapshotChanged(snap)
    }

    /// 供测试模拟被控端宿主机有人手动拖动窗口触发 `user_overridden = true` 让权。
    public func simulateHostWindowFitUserOverridden() {
        let snap = lock.withLock {
            currentSnapshot.mobileWindowFitUserOverridden = true
            return currentSnapshot
        }
        callbacks.onSnapshotChanged(snap)
    }

    /// 供测试模拟连接至旧版（`<= v0.1.10`，不支持单窗就地自适应）被控端。
    public func simulateLegacyHostWithoutViewportFit() {
        let snap = lock.withLock {
            currentSnapshot.capabilities.supportsMobileViewportFit = false
            return currentSnapshot
        }
        callbacks.onSnapshotChanged(snap)
    }

    public func adjustRemoteFontZoom(delta: Int32) async throws {
        let delayMs = lock.withLock { fontZoomDelayMs }
        if delayMs > 0 && delta != 0 {
            try? await Task.sleep(for: .milliseconds(delayMs))
        }
        let snap = lock.withLock {
            sentFontZoomDeltas.append(delta)
            if delta == 0 {
                currentSnapshot.remoteFontZoomSteps = 0
            } else {
                currentSnapshot.remoteFontZoomSteps = min(max(currentSnapshot.remoteFontZoomSteps + delta, -8), 8)
            }
            return currentSnapshot
        }
        callbacks.onSnapshotChanged(snap)
    }

    public func restoreAllRemoteWindows() async throws {
        let snap = lock.withLock {
            restoreAllWindowsCallCount += 1
            currentSnapshot.mobileWindowFitEnabled = false
            currentSnapshot.mobileWindowFitActive = false
            currentSnapshot.mobileWindowFitUserOverridden = false
            currentSnapshot.remoteFontZoomSteps = 0
            return currentSnapshot
        }
        callbacks.onSnapshotChanged(snap)
    }

    public func diagnoseSessionLink() async throws -> LinkDiagnosisSnapshot {
        lock.withLock { mockDiagnosis }
    }

    public func listRemoteAppsV2() async throws -> [RemoteAppItem] {
        []
    }
}

extension MockMobileBackend {
    public static func defaultMockDiagnosis(isLocalOnly: Bool) -> LinkDiagnosisSnapshot {
        LinkDiagnosisSnapshot(
            cause: isLocalOnly ? .localTunHijack : .directHealthy,
            level: isLocalOnly ? .warning : .good,
            qualityVerdict: .good,
            headline: isLocalOnly ? "检测到本机虚拟网卡代理分流" : "局域网 P2P 直连状态优良",
            detail: isLocalOnly
                ? "建议将 nnDesk 服务与 STUN 加入代理软件直连白名单以获得最低延迟。"
                : "当前走同网段 UDP 直连，零中继损耗。",
            suggestGuides: isLocalOnly,
            pathMode: isLocalOnly ? .unknown : .lan,
            remoteAddr: isLocalOnly ? nil : "192.168.1.20:49321",
            localAddr: "192.168.1.15:52100",
            rttAvgMs: isLocalOnly ? 0 : 9,
            rttMinMs: isLocalOnly ? 0 : 7,
            rttMaxMs: isLocalOnly ? 0 : 12,
            jitterMs: isLocalOnly ? 0 : 1,
            uplinkMbps: isLocalOnly ? 0 : 48.5,
            downlinkMbps: isLocalOnly ? 0 : 62.0,
            lossPercent: 0,
            localEnv: PeerNetEnvModel(
                natKind: .cone,
                natLabelZh: "全锥形 NAT",
                hasGlobalIpv6: true,
                tunInterface: isLocalOnly ? "utun4" : nil,
                proxyDetected: isLocalOnly
            ),
            remoteEnv: PeerNetEnvModel(natKind: .cone, natLabelZh: "全锥形 NAT", hasGlobalIpv6: true),
            clashMihomoRules: "rules:\n  - PROCESS-NAME,nndesk-host,DIRECT",
            clashFakeIpFilter: "  - '+.nndesk.local'",
            surgeRules: "PROCESS-NAME,nndesk-host,DIRECT",
            singBoxRules: "{\"route\":{\"rules\":[{\"process_name\":[\"nndesk-host\"],\"outbound\":\"direct\"}]}}",
            aiAgentPrompt: "请先备份 Clash 配置再添加 nnDesk DIRECT 规则并验证。",
            aiChatPrompt: "请指导我如何在代理客户端中为 nnDesk 配置 UDP 直连豁免。"
        )
    }

    public func listRemoteAppsV2(target: ToolLaunchTarget) async throws -> [RemoteAppItem] {
        let items = lock.withLock { mockRemoteApps }
        let running = items.filter(\.isRunning)
        let idle = items.filter { !$0.isRunning }
        return running + idle
    }

    public func filterRemoteApps(_ apps: [RemoteAppItem], query: String) -> [RemoteAppItem] {
        RemoteAppSearchFilter.filter(apps, query: query)
    }

    public func diagnoseSessionLink(sessionHandle: Int64) async throws -> LinkDiagnosisSnapshot {
        lock.withLock { lastSessionClient?.mockDiagnosis ?? mockDiagnosis }
    }

    public func diagnoseDeviceLink(target: ToolLaunchTarget) async throws -> LinkDiagnosisSnapshot {
        lock.withLock { mockDiagnosis }
    }

    public func diagnoseLocalLink() async throws -> LinkDiagnosisSnapshot {
        lock.withLock { mockDiagnosis }
    }
}
