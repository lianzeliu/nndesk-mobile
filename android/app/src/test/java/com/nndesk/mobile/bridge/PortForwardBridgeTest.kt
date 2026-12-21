// @author kongweiguang
package com.nndesk.mobile.bridge

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PortForwardBridgeTest {

    @Test
    fun `port forward presets cover all 7 quick templates and map SSH 22 to 10022`() {
        val labels = PortForwardPresetUi.DEFAULT_PRESETS.map { it.label }
        assertEquals(
            listOf(
                "Web 5173",
                "Web 8080",
                "Web 3000",
                "SSH 22",
                "RDP 3389",
                "MySQL 3306",
                "Redis 6379",
            ),
            labels,
        )
        val sshPreset = PortForwardPresetUi.DEFAULT_PRESETS.first { it.remotePort == 22 }
        assertEquals(10022, sshPreset.suggestedLocalPort)
        assertFalse(sshPreset.isWebHttp)
    }

    @Test
    fun `port forward controller rejects privileged or conflicting ports and suggests free port`() {
        val ctrl = FakePortForwardController()

        // <1024 特权端口预检返回不可用并自动推荐 10022
        val sshCheck = ctrl.checkLocalPort(22)
        assertFalse(sshCheck.available)
        assertEquals(10022, sshCheck.suggestedPort)

        // 添加 Web 5173 映射成功，支持浏览器预览与复制完整 URL
        ctrl.addTunnel(name = "前端调试", localPort = 5173, remoteHost = "127.0.0.1", remotePort = 5173)
        assertEquals(1, ctrl.state.value.tunnels.size)
        val webTunnel = ctrl.state.value.tunnels.first()
        assertTrue(webTunnel.supportsBrowserPreview)
        assertEquals("http://127.0.0.1:5173", webTunnel.browserPreviewUrl)

        ctrl.copyLocalAddress(webTunnel)
        assertEquals("http://127.0.0.1:5173", ctrl.lastCopiedText)
        ctrl.openInBrowser(webTunnel)
        assertEquals("http://127.0.0.1:5173", ctrl.lastOpenedBrowserUrl)

        // 再次绑定同一 5173 端口触发冲突拦截并推荐 5174
        ctrl.addTunnel(name = "冲突测试", localPort = 5173, remoteHost = "127.0.0.1", remotePort = 8080)
        assertEquals(1, ctrl.state.value.tunnels.size)
        assertEquals(5174, ctrl.state.value.lastPortCheck?.suggestedPort)

        // 移除隧道后 5173 立即恢复可用
        ctrl.removeTunnel(webTunnel.ruleId)
        assertTrue(ctrl.state.value.tunnels.isEmpty())
        assertTrue(ctrl.checkLocalPort(5173).available)
    }

}
