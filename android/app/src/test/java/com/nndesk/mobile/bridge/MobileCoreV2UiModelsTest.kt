// @author kongweiguang
package com.nndesk.mobile.bridge

import com.nndesk.mobile.core.MobileAuthKind
import com.nndesk.mobile.core.MobileDiagHealthLevel
import com.nndesk.mobile.core.MobileInteractionMode
import com.nndesk.mobile.core.MobileLinkDiagnosis
import com.nndesk.mobile.core.MobileLinkPathMode
import com.nndesk.mobile.core.MobileLinkQualityVerdict
import com.nndesk.mobile.core.MobileLinkRootCause
import com.nndesk.mobile.core.MobileNatTopologyKind
import com.nndesk.mobile.core.MobilePeerNetEnv
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * 验证 `@mobile-core` 新绑定 UI 模型与逻辑闭环（任务 3）：
 * 1. 快速启动搜索（中文全拼/首字母 `wx` 搜微信、英文名、窗口标题）与「运行中」应用置顶；
 * 2. 白话链路诊断映射、代理直连规则多风格切换（Clash/Mihomo + fake-ip-filter、Surge、Sing-box）与 AI 提示词角色切换；
 * 3. 跨平台免驱动「单窗就地自适应」与 `A- / 100% / A+` 远端缩放交互闭环。
 */
class MobileCoreV2UiModelsTest {

    @Test
    fun `quick launch pins running apps and filters by pinyin initials and titles`() {
        val apps = listOf(
            RemoteAppItemUi(
                name = "记事本",
                executablePath = "C:\\Windows\\notepad.exe",
                englishName = "Notepad",
                isRunning = false,
            ),
            RemoteAppItemUi(
                name = "微信",
                executablePath = "C:\\Program Files\\Tencent\\WeChat\\WeChat.exe",
                englishName = "WeChat",
                isRunning = true,
                windowTitles = listOf("产品讨论群"),
            ),
            RemoteAppItemUi(
                name = "Visual Studio Code",
                executablePath = "C:\\Users\\k\\AppData\\Local\\Programs\\VSCode\\Code.exe",
                isRunning = true,
                windowTitles = listOf("nndesk - RemoteSessionScreen.kt"),
            ),
        )

        val section = DeviceAppsSectionUi(remoteApps = apps)
        // 运行中的应用必须稳定置顶
        assertTrue(section.mergedApps[0].isRunning)
        assertTrue(section.mergedApps[1].isRunning)
        assertFalse(section.mergedApps[2].isRunning)

        // 首字母 wx / 全拼 weixin 命中微信，窗口标题命中 VS Code
        val byInitials = filterQuickLaunchApps(section.mergedApps, "wx")
        assertEquals(listOf("微信"), byInitials.map { it.name })

        val byFullPinyin = filterQuickLaunchApps(section.mergedApps, "weixin")
        assertEquals(listOf("微信"), byFullPinyin.map { it.name })

        val byWindowTitle = filterQuickLaunchApps(section.mergedApps, "RemoteSessionScreen")
        assertEquals(listOf("Visual Studio Code"), byWindowTitle.map { it.name })
    }

    @Test
    fun `link diagnosis mapper formats proxy rules ai prompts and metrics cleanly`() {
        val env = MobilePeerNetEnv(
            natKind = MobileNatTopologyKind.SYMMETRIC,
            natLabelZh = "对称 NAT",
            hasGlobalIpv6 = false,
            tunInterface = "utun4",
            proxyDetected = true,
            hwEncode = true,
            captureBackend = "dxgi",
            missingPermissions = emptyList(),
        )
        val ui = MobileLinkDiagnosis(
            cause = MobileLinkRootCause.LOCAL_TUN_HIJACK,
            level = MobileDiagHealthLevel.WARNING,
            qualityVerdict = MobileLinkQualityVerdict.HIGH_LATENCY,
            headline = "检测到本机 TUN 代理接管了直连流量",
            detail = "请将 nnDesk 加入直连规则与 fake-ip-filter。",
            suggestGuides = true,
            pathMode = MobileLinkPathMode.RELAY,
            remoteAddr = "relay.example.com:3340",
            localAddr = "198.18.0.1:51234",
            rttAvgMs = 68,
            rttMinMs = 54,
            rttMaxMs = 92,
            jitterMs = 9,
            uplinkMbps = 12.5f,
            downlinkMbps = 28.4f,
            lossPercent = 1.2f,
            localEnv = env,
            remoteEnv = env,
            clashMihomoRules = "- PROCESS-NAME,nndesk-desktop.exe,DIRECT",
            clashFakeIpFilter = "- '*.nndesk.local'",
            surgeRules = "PROCESS-NAME,nndesk-desktop,DIRECT",
            singBoxRules = "{\"outbound\":\"direct\"}",
            aiAgentPrompt = "AGENT_PROMPT_BODY",
            aiChatPrompt = "CHAT_PROMPT_BODY",
        ).toUiDiagnosis()

        assertEquals(LinkDiagHealthUi.WARNING, ui.level)
        assertEquals("加密中继转发 (Relay)", ui.pathLabel)
        assertTrue(ui.proxyRulesFor(ProxyRuleFlavorUi.CLASH_MIHOMO).contains("PROCESS-NAME"))
        assertEquals(1, Regex("fake-ip-filter").findAll(ui.proxyRulesFor(ProxyRuleFlavorUi.CLASH_MIHOMO)).count())
        // 预嵌了 fake-ip-filter 段时必须幂等，绝不重复输出两份
        val preEmbedded = ui.copy(
            clashMihomoRules = "rules:\n  - PROCESS-NAME,nndesk-desktop.exe,DIRECT\n\ndns:\n  fake-ip-filter:\n    - '*.nndesk.local'",
            clashFakeIpFilter = "    - '*.nndesk.local'",
        )
        assertEquals(1, Regex("fake-ip-filter").findAll(preEmbedded.proxyRulesFor(ProxyRuleFlavorUi.CLASH_MIHOMO)).count())
        assertEquals("PROCESS-NAME,nndesk-desktop,DIRECT", ui.proxyRulesFor(ProxyRuleFlavorUi.SURGE))
        assertEquals("{\"outbound\":\"direct\"}", ui.proxyRulesFor(ProxyRuleFlavorUi.SING_BOX))
        assertEquals("AGENT_PROMPT_BODY", ui.aiPromptFor(AiPromptRoleUi.AGENT))
        assertEquals("CHAT_PROMPT_BODY", ui.aiPromptFor(AiPromptRoleUi.CHAT))
        assertTrue(ui.metricsSummary().contains("RTT 68ms"))
        assertTrue(ui.metricsSummary().contains("抖动 9ms"))
    }

    @Test
    fun `fake session controller closes loop for mobile window fit font zoom and diagnosis`() {
        val controller = FakeRemoteSessionController()
        controller.setMobileWindowFit(true, 412, 915, 275, false)
        assertTrue(controller.state.value.mobileWindowFitEnabled)
        assertTrue(controller.state.value.mobileWindowFitActive)

        controller.adjustRemoteFontZoom(1)
        controller.adjustRemoteFontZoom(1)
        assertEquals(2, controller.state.value.remoteFontZoomSteps)
        controller.adjustRemoteFontZoom(-1)
        assertEquals(1, controller.state.value.remoteFontZoomSteps)
        controller.adjustRemoteFontZoom(0)
        assertEquals(0, controller.state.value.remoteFontZoomSteps)

        controller.restoreAllRemoteWindows()
        assertFalse(controller.state.value.mobileWindowFitEnabled)
        assertEquals(0, controller.state.value.remoteFontZoomSteps)

        controller.runLinkDiagnosis()
        assertEquals(LinkDiagHealthUi.GOOD, controller.state.value.linkDiagnosis?.level)
    }

    @Test
    fun `one shot power uses full control mode with credential and custom apps inherit remote running metadata`() {
        val device = DeviceCardUi(
            deviceId = "d-pwr",
            endpointId = "ep-pwr",
            name = "Office-PC",
            lanAddresses = listOf("192.168.10.2:19190", "203.0.113.8:19190"),
            relayUrl = "https://relay.example.com/",
        )
        val powerReq = RustSystemHelpers.buildOneShotPowerRequest(device, pinOrPassword = "847291")
        assertEquals(MobileInteractionMode.MOUSE_POINTER, powerReq.initialInteractionMode)
        assertEquals(MobileAuthKind.TEMPORARY_PIN, powerReq.authKind)
        assertEquals("847291", powerReq.credential)
        assertEquals(device.lanAddresses, powerReq.directAddrs)
        assertEquals("https://relay.example.com/", powerReq.relayUrl)

        val customWeChat = RemoteAppItemUi(
            name = "我的微信",
            executablePath = "C:\\Program Files\\Tencent\\WeChat\\WeChat.exe",
            isCustom = true,
        )
        val remoteWeChat = RemoteAppItemUi(
            name = "微信",
            executablePath = "c:\\program files\\tencent\\wechat\\wechat.exe",
            englishName = "WeChat",
            isRunning = true,
            windowTitles = listOf("项目群"),
        )
        val merged = DeviceAppsSectionUi(remoteApps = listOf(remoteWeChat), customApps = listOf(customWeChat)).mergedApps
        assertEquals(1, merged.size)
        assertTrue(merged[0].isCustom)
        assertTrue(merged[0].isRunning)
        assertEquals("WeChat", merged[0].englishName)
        assertEquals(listOf("项目群"), merged[0].windowTitles)
        assertEquals(RemoteAppCategoryUi.CHAT_SOCIAL, merged[0].category)

        // P0-1：默认操控模式为「单指滚屏」时建连请求必须 1:1 透传 TOUCH_SCROLL，绝不降级 DIRECT_TOUCH
        val scrollReq = buildMobileConnectRequest(
            params = ConnectSessionParams(targetTicketOrEndpoint = "ep-scroll"),
            matchedCard = device,
            preferences = MobilePreferencesUi(defaultInteractionMode = SessionInteractionMode.SCROLL),
            maxScreenFps = 120,
        )
        assertEquals(MobileInteractionMode.TOUCH_SCROLL, scrollReq.initialInteractionMode)
    }
}
