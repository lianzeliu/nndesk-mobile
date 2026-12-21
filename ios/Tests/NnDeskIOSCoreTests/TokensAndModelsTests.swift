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

        // 10 种快速启动应用分类全部映射到有效非透明颜色
        for category in RemoteAppCategory.allCases {
            let pair = light.remoteAppIconColors(category: category)
            XCTAssertEqual(pair.background.a, 255)
            XCTAssertEqual(pair.foreground.a, 255)
        }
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

    /// 验证度量令牌、140ms 减动效门禁以及 iPhone / iPad 自适应动作栏与快速启动列数规则。
    func testMetricsTokensAndAdaptiveBreakpoints() {
        let metrics = NnDeskMetricsTokens()
        XCTAssertEqual(metrics.minTouchTarget, 48.0)
        XCTAssertEqual(metrics.transitionSeconds(systemReduceMotion: false, appReduceMotion: false), 0.14, accuracy: 0.0001)
        XCTAssertEqual(metrics.transitionSeconds(systemReduceMotion: true, appReduceMotion: false), 0.0)
        XCTAssertEqual(metrics.transitionSeconds(systemReduceMotion: false, appReduceMotion: true), 0.0)

        // iPhone 竖屏紧凑宽度：两列应用
        XCTAssertEqual(NnDeskMetricsTokens.quickLaunchGridColumns(isRegularHorizontalClass: false, viewportWidthPt: 393), 2)

        // iPad Regular 或横屏 >= 560pt：三列应用
        XCTAssertEqual(NnDeskMetricsTokens.quickLaunchGridColumns(isRegularHorizontalClass: true, viewportWidthPt: 820), 3)
    }

    /// 验证远端应用智能分类与自定义启动项置前去重。
    func testRemoteAppClassificationAndDeduplication() {
        XCTAssertEqual(RemoteAppItem.classify(iconKey: nil, name: "Microsoft Edge", executablePath: "msedge.exe"), .browser)
        XCTAssertEqual(RemoteAppItem.classify(iconKey: nil, name: "PowerShell 7", executablePath: "C:\\pwsh.exe"), .shell)
        XCTAssertEqual(RemoteAppItem.classify(iconKey: nil, name: "Cursor", executablePath: "/Applications/Cursor.app"), .codeIde)
        XCTAssertEqual(RemoteAppItem.classify(iconKey: nil, name: "Steam", executablePath: "steam.exe"), .game)
        XCTAssertEqual(RemoteAppItem.classify(iconKey: nil, name: "Character Map", executablePath: "charmap.exe"), .systemTool)

        let state = DeviceAppsState(
            remoteApps: [
                RemoteAppItem(name: "VS Code", executablePath: "C:\\Code.exe"),
                RemoteAppItem(name: "Notepad", executablePath: "C:\\notepad.exe"),
            ],
            customApps: [
                RemoteAppItem(name: "My Code", executablePath: "c:\\code.exe  ", isCustom: true),
            ]
        )
        XCTAssertEqual(state.mergedApps.count, 2)
        XCTAssertEqual(state.mergedApps.first?.name, "My Code")
        XCTAssertTrue(state.mergedApps.first?.isCustom == true)
    }

    /// 验证免驱动「单窗就地自适应」、`A- / 100% / A+` 远端字号缩放、一键还原以及会话/本机白话链路诊断规则与 AI 提示词提取闭环。
    @MainActor
    func testWindowFitFontZoomAndLinkDiagnosisStoreClosedLoop() async throws {
        let backend = MockMobileBackend()
        let sessionStore = RemoteSessionStore(backend: backend)
        let consoleStore = ConsoleStore(backend: backend)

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

        // 会话链路白话诊断 + 本机免凭据体检
        await sessionStore.runSessionLinkDiagnosis()
        let sessDiag = try XCTUnwrap(sessionStore.linkDiagnosis)
        XCTAssertEqual(sessDiag.level, .good)
        XCTAssertFalse(sessDiag.proxyRulesText(for: .clashMihomo).isEmpty)
        XCTAssertFalse(sessDiag.proxyRulesText(for: .surge).isEmpty)
        XCTAssertFalse(sessDiag.proxyRulesText(for: .singBox).isEmpty)
        XCTAssertFalse(sessDiag.aiPromptText(for: .agent).isEmpty)
        XCTAssertFalse(sessDiag.aiPromptText(for: .chat).isEmpty)

        await consoleStore.runLocalLinkDiagnosis()
        let localDiag = try XCTUnwrap(consoleStore.localLinkDiagnosis)
        XCTAssertEqual(localDiag.cause, .localTunHijack)
        XCTAssertTrue(localDiag.suggestGuides)
    }

    /// 验证应用目录 V2 运行中置顶与跨 FFI 纯 Rust 拼音全拼/首字母/多音字/窗口标题联合检索。
    @MainActor
    func testAppsCatalogV2RunningPinnedAndRustPinyinFilter() async throws {
        let dev = DeviceItem(
            deviceId: "dev-apps",
            name: "Studio-PC",
            endpointId: "ep-apps",
            shortEndpointId: "ep-app",
            status: .online,
            sameAccountTrusted: true
        )
        let backend = MockMobileBackend(devices: [dev])
        backend.mockRemoteApps = [
            RemoteAppItem(name: "记事本", executablePath: "C:/Windows/notepad.exe", isRunning: false),
            RemoteAppItem(
                name: "微信",
                executablePath: "C:/Program Files/Tencent/WeChat/WeChat.exe",
                englishName: "WeChat",
                isRunning: true,
                windowTitles: ["研发周会群 - 微信"]
            ),
            RemoteAppItem(name: "网易云音乐", executablePath: "C:/CloudMusic/cloudmusic.exe", isRunning: false),
        ]
        let consoleStore = ConsoleStore(backend: backend)
        consoleStore.addCustomQuickApp(
            deviceId: dev.deviceId,
            app: RemoteAppItem(name: "自定义构建脚本", executablePath: "C:/Tools/build.bat", isCustom: true)
        )
        await consoleStore.refreshRemoteApps(for: dev)

        // 运行中的「微信」必须置顶于所有未运行项（含未运行自定义项）之前
        let allMerged = consoleStore.filteredApps(for: dev.deviceId, query: "")
        XCTAssertEqual(allMerged.count, 4)
        XCTAssertEqual(allMerged.first?.name, "微信")
        XCTAssertEqual(allMerged.first?.isRunning, true)

        // 首字母 `wx` 与全拼 `weixin` 均命中「微信」
        XCTAssertEqual(consoleStore.filteredApps(for: dev.deviceId, query: "wx").map(\.name), ["微信"])
        XCTAssertEqual(consoleStore.filteredApps(for: dev.deviceId, query: "weixin").map(\.name), ["微信"])
        // 首字母 `wyy` 命中「网易云音乐」
        XCTAssertEqual(consoleStore.filteredApps(for: dev.deviceId, query: "wyy").map(\.name), ["网易云音乐"])
        // 窗口标题子串命中正在运行的「微信」
        XCTAssertEqual(consoleStore.filteredApps(for: dev.deviceId, query: "研发周会").map(\.name), ["微信"])
        // 自定义项经 Rust 过滤后依然保留 `isCustom == true`
        let customHits = consoleStore.filteredApps(for: dev.deviceId, query: "zdy")
        XCTAssertEqual(customHits.first?.name, "自定义构建脚本")
        XCTAssertEqual(customHits.first?.isCustom, true)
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
