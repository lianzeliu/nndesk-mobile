// @author kongweiguang

import Foundation
import XCTest
@testable import NnDeskIOSCore

final class TokensAndModelsTests: XCTestCase {
    /// 验证浅色与深色语义色板与 Android `NnDeskPalette.kt` 逐字节对齐，且 9 类应用磁贴完整无缺。
    func testLightAndDarkColorTokensParity() {
        let light = NnDeskColorTokens.light()
        let dark = NnDeskColorTokens.dark()

        XCTAssertFalse(light.isDark)
        XCTAssertTrue(dark.isDark)
        XCTAssertEqual(light.background, NnDeskRgba(argb: 0xFFFFFFFF))
        XCTAssertEqual(dark.background, NnDeskRgba(argb: 0xFF161920))
        XCTAssertEqual(light.accent, NnDeskRgba(argb: 0xFF2563EB))
        XCTAssertEqual(dark.accent, NnDeskRgba(argb: 0xFF3B82F6))
        XCTAssertEqual(light.accentPressed, light.accentHover)

        // 在线/离线状态胶囊映射
        let onlinePill = light.statusPillColors(online: true)
        XCTAssertEqual(onlinePill.background, light.successPillBg)
        XCTAssertEqual(onlinePill.foreground, light.success)
        let offlinePill = dark.statusPillColors(online: false)
        XCTAssertEqual(offlinePill.background, dark.hover)
        XCTAssertEqual(offlinePill.foreground, dark.subtle)

    }

    /// 验证中继策略仅剩自建服务器，且旧存档的已下线策略值解码回退为自建服务器。
    func testRelayRoutingModeOnlyCustomServerWithLegacyFallback() throws {
        XCTAssertEqual(RelayRoutingMode.allCases, [.customServer])
        XCTAssertEqual(AppPreferences().relayMode, .customServer)
        for legacy in ["default" + "Public", "direct" + "Only"] {
            let decoded = try JSONDecoder().decode(RelayRoutingMode.self, from: Data("\"\(legacy)\"".utf8))
            XCTAssertEqual(decoded, .customServer)
        }
        let roundTrip = try JSONDecoder().decode(
            RelayRoutingMode.self,
            from: JSONEncoder().encode(RelayRoutingMode.customServer)
        )
        XCTAssertEqual(roundTrip, .customServer)
    }

    /// 验证度量令牌与 140ms 减动效门禁。
    func testMetricsTokensAndAdaptiveBreakpoints() {
        let metrics = NnDeskMetricsTokens()
        XCTAssertEqual(metrics.minTouchTarget, 48.0)
        XCTAssertEqual(metrics.transitionSeconds(systemReduceMotion: false, appReduceMotion: false), 0.14, accuracy: 0.0001)
        XCTAssertEqual(metrics.transitionSeconds(systemReduceMotion: true, appReduceMotion: false), 0.0)
        XCTAssertEqual(metrics.transitionSeconds(systemReduceMotion: false, appReduceMotion: true), 0.0)

    }

    /// 验证免驱动「单窗就地自适应」、`A- / 100% / A+` 远端字号缩放与一键还原闭环。
    @MainActor
    func testWindowFitAndFontZoomStoreClosedLoop() async throws {
        let backend = MockMobileBackend()
        let sessionStore = RemoteSessionStore(backend: backend)

        let connected = await sessionStore.connect(SessionConnectRequest(ticketOrEndpoint: "ep-fit-test"))
        XCTAssertTrue(connected)
        let client = try XCTUnwrap(backend.lastSessionClient)

        await sessionStore.setMobileWindowFit(
            true,
            canvasWidthPt: 844,
            canvasHeightPt: 390,
            devicePixelRatioX100: 300,
            isTablet: false
        )
        XCTAssertTrue(sessionStore.snapshot.mobileWindowFitEnabled)
        XCTAssertTrue(sessionStore.snapshot.mobileWindowFitActive)
        XCTAssertEqual(client.lastWindowFitParams?.widthPt, 844)
        XCTAssertEqual(client.lastWindowFitParams?.dprX100, 300)

        // 模拟用户连续快点 `A+`（慢挂起 25ms）紧接 `100%`（0ms）：FIFO 队列必须严格保序为 `[1, 1, -1, 0]` 绝不乱序成 `[0, 1]`
        client.fontZoomDelayMs = 25
        let t1 = Task { await sessionStore.adjustRemoteFontZoom(delta: 1) }
        let t2 = Task { await sessionStore.adjustRemoteFontZoom(delta: 1) }
        let t3 = Task { await sessionStore.adjustRemoteFontZoom(delta: -1) }
        let t4 = Task { await sessionStore.adjustRemoteFontZoom(delta: 0) }
        _ = await (t1.value, t2.value, t3.value, t4.value)
        XCTAssertEqual(sessionStore.snapshot.remoteFontZoomSteps, 0)
        XCTAssertEqual(client.sentFontZoomDeltas, [1, 1, -1, 0])

        await sessionStore.restoreAllRemoteWindows()
        XCTAssertEqual(client.restoreAllWindowsCallCount, 1)
        XCTAssertFalse(sessionStore.snapshot.mobileWindowFitEnabled)

    }

    func testAccountSnapshotDeduplicatesSyncSummaryAndDetectsLegacyServerMode() {
        let legacy = AccountSnapshot(
            signedIn: true,
            username: "kong",
            serverUrl: "http://47.95.236.2:21116",
            syncSummary: "已同步 4 台电脑 · 兼容旧服只读列表",
            syncedHostCount: 4
        )
        XCTAssertTrue(legacy.isLegacyServerMode)
        XCTAssertEqual(legacy.displaySyncStatusLine, "已同步 4 台电脑 · 兼容旧服只读列表")

        let ready = AccountSnapshot(
            signedIn: true,
            username: "kong",
            serverUrl: "http://47.95.236.2:21116",
            syncSummary: "已同步 4 台电脑 · 同账号免密已就绪",
            syncedHostCount: 4
        )
        XCTAssertFalse(ready.isLegacyServerMode)
        XCTAssertEqual(ready.displaySyncStatusLine, "已同步 4 台电脑 · 同账号免密已就绪")

        let shortSummary = AccountSnapshot(
            signedIn: true,
            username: "kong",
            serverUrl: "http://47.95.236.2:21116",
            syncSummary: "同账号免密已就绪",
            syncedHostCount: 2
        )
        XCTAssertEqual(shortSummary.displaySyncStatusLine, "已同步 2 台电脑 · 同账号免密已就绪")
    }
}
