// @author kongweiguang
package com.nndesk.mobile.ui.tools

import com.nndesk.mobile.bridge.FakeFileTransferController
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * 文件传输控制器核心业务闭环单元测试。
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
}
