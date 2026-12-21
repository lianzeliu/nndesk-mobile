// @author kongweiguang
package com.nndesk.mobile.bridge

import com.nndesk.mobile.core.MobileAuthKind
import com.nndesk.mobile.core.MobileInteractionMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * 验证 `@mobile-core` 新绑定 UI 模型与逻辑闭环：
 * 跨平台免驱动「单窗就地自适应」与 `A- / 100% / A+` 远端缩放交互闭环。
 */
class MobileCoreV2UiModelsTest {

    @Test
    fun `fake session controller closes loop for mobile window fit and font zoom`() {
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
    }

    @Test
    fun `one shot power uses full control mode with credential`() {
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
