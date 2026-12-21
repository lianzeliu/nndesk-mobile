// @author kongweiguang
package com.nndesk.mobile.ui.tools

import com.nndesk.mobile.bridge.FakeFileTransferController
import com.nndesk.mobile.bridge.FakePortForwardController
import com.nndesk.mobile.bridge.PortForwardPresetUi
import com.nndesk.mobile.bridge.PortTunnelStateUi
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * 文件传输与端口映射控制器核心业务闭环单元测试。
 */
class ToolsControllerIntegrationTest {

    /** 验证文件传输控制器支持新建远端文件夹、返回上级至盘符根列表与状态清理。 */
    @Test
    fun fileTransferController_supportsCreateFolderAndNavigateToRoots() {
        val controller = FakeFileTransferController()
        controller.createRemoteDirectory("Builds")
        assertTrue(controller.state.value.entries.any { it.name == "Builds" })

        controller.navigateToRoots()
        assertEquals("", controller.state.value.currentPath)
        assertTrue(controller.state.value.entries.isNotEmpty())
    }

    /**
     * 验证端口映射全套闭环：7 项预设模板完整性、`<1024` 特权端口推荐 `10022`、
     * 端口占用冲突智能顺延、Web 服务浏览器预览与一键复制断开。
     */
    @Test
    fun portForward_presetsPrivilegePortConflictAndBrowserPreviewWorkEndToEnd() {
        val controller = FakePortForwardController()
        val presetLabels = PortForwardPresetUi.DEFAULT_PRESETS.map { it.label }
        assertEquals(
            listOf("Web 5173", "Web 8080", "Web 3000", "SSH 22", "RDP 3389", "MySQL 3306", "Redis 6379"),
            presetLabels,
        )

        // 1. Android <1024 特权端口（如 SSH 22）表单校验应拦截并智能推荐 10022
        val sshInvalid = validatePortForwardForm(
            nameDraft = "SSH",
            remoteHostDraft = "",
            remotePortDraft = "22",
            localPortDraft = "22",
            existingTunnels = emptyList(),
            portCheckProvider = controller::checkLocalPort,
        )
        assertFalse(sshInvalid.isValid)
        assertEquals(10022, sshInvalid.suggestedLocalPort)
        assertEquals("127.0.0.1", sshInvalid.normalizedRemoteHost)

        // 2. 建立 Web 5173 映射后，再次申请 5173 应提示冲突并智能推荐 5174
        controller.addTunnel(name = "Vite Web 开发服", localPort = 5173, remoteHost = "127.0.0.1", remotePort = 5173)
        assertEquals(1, controller.state.value.tunnels.size)
        val webTunnel = controller.state.value.tunnels.first()
        assertTrue(webTunnel.supportsBrowserPreview)
        assertEquals("http://127.0.0.1:5173", webTunnel.browserPreviewUrl)

        val conflictCheck = validatePortForwardForm(
            nameDraft = "第二个前端",
            remoteHostDraft = "127.0.0.1",
            remotePortDraft = "5173",
            localPortDraft = "5173",
            existingTunnels = controller.state.value.tunnels,
            portCheckProvider = controller::checkLocalPort,
        )
        assertFalse(conflictCheck.isValid)
        assertEquals(5174, conflictCheck.suggestedLocalPort)

        // 3. 复制地址、调起浏览器预览、暂停与断开移除闭环
        controller.copyLocalAddress(webTunnel)
        assertEquals("http://127.0.0.1:5173", controller.lastCopiedText)

        controller.openInBrowser(webTunnel)
        assertEquals("http://127.0.0.1:5173", controller.lastOpenedBrowserUrl)

        controller.setTunnelEnabled(webTunnel.ruleId, false)
        assertEquals(PortTunnelStateUi.STOPPED, controller.state.value.tunnels.first().state)

        controller.removeTunnel(webTunnel.ruleId)
        assertTrue(controller.state.value.tunnels.isEmpty())
    }
}
