// @author kongweiguang
package com.nndesk.mobile.bridge

import com.nndesk.mobile.bridge.RustCoreMappers.toCoreApp
import com.nndesk.mobile.bridge.RustCoreMappers.toUiApp
import com.nndesk.mobile.bridge.RustCoreMappers.toUiCheck
import com.nndesk.mobile.bridge.RustCoreMappers.toUiTunnel
import com.nndesk.mobile.core.MobileAuthKind
import com.nndesk.mobile.core.MobileException
import com.nndesk.mobile.core.MobileLocalPortCheck
import com.nndesk.mobile.core.MobilePortForwardTunnel
import com.nndesk.mobile.core.MobilePortTunnelState
import com.nndesk.mobile.core.MobileRemoteAppItem
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class RustCoreMappersTest {

    @Test
    fun `resolves auth kind accurately from credential format`() {
        assertEquals(MobileAuthKind.TRUSTED_PEER, RustCoreMappers.resolveAuthKind(""))
        assertEquals(MobileAuthKind.TRUSTED_PEER, RustCoreMappers.resolveAuthKind("   "))
        assertEquals(MobileAuthKind.TEMPORARY_PIN, RustCoreMappers.resolveAuthKind("847291"))
        assertEquals(MobileAuthKind.UNATTENDED_PASSWORD, RustCoreMappers.resolveAuthKind("p@ssw0rd!"))
        assertEquals(MobileAuthKind.UNATTENDED_PASSWORD, RustCoreMappers.resolveAuthKind("12345a"))
    }

    @Test
    fun `unwraps clean Chinese reason from MobileException without reason prefix`() {
        val authErr = MobileException.AuthFailed("临时验证码已过期")
        assertEquals("临时验证码已过期", RustCoreMappers.readableError(authErr))
    }

    @Test
    fun `maps MobileRemoteAppItem and MobilePortForwardTunnel cleanly between UniFFI and UI`() {
        val coreApp = MobileRemoteAppItem(
            name = "Windows PowerShell",
            executablePath = "C:\\Program Files\\PowerShell\\7\\pwsh.exe",
            iconKey = "terminal",
            args = listOf("-NoLogo"),
        )
        val uiApp = coreApp.toUiApp()
        assertEquals("Windows PowerShell", uiApp.name)
        assertEquals(RemoteAppCategoryUi.TERMINAL, uiApp.category)
        assertEquals(listOf("-NoLogo"), uiApp.toCoreApp().args)

        val check = MobileLocalPortCheck(
            requestedPort = 22,
            available = false,
            suggestedPort = 10022,
            reason = "特权端口受限",
        ).toUiCheck()
        assertEquals(10022, check.suggestedPort)

        val tunnel = MobilePortForwardTunnel(
            ruleId = "r-1",
            name = "Web 5173",
            bindHost = "127.0.0.1",
            localPort = 5173,
            remoteHost = "127.0.0.1",
            remotePort = 5173,
            enabled = true,
            state = MobilePortTunnelState.LISTENING,
            activeConnections = 2,
            totalConnections = 9L,
            bytesTx = 1024L,
            bytesRx = 4096L,
            localUrlHint = "http://127.0.0.1:5173",
            lastError = null,
        ).toUiTunnel()
        assertEquals(PortTunnelStateUi.LISTENING, tunnel.state)
        assertTrue(tunnel.supportsBrowserPreview)
        assertEquals("http://127.0.0.1:5173", tunnel.browserPreviewUrl)
    }

    @Test
    fun accountStateUi_preservesCoreSyncSummaryAndDetectsLegacyServerMode() {
        val legacy = AccountStateUi(
            loggedIn = true,
            serverUrl = "http://47.95.236.2:21116",
            username = "kong",
            syncedDeviceCount = 4,
            syncSummary = "已同步 4 台电脑 · 兼容旧服只读列表",
        )
        assertTrue(legacy.isLegacyServerMode)
        assertEquals("已同步 4 台电脑 · 兼容旧服只读列表", legacy.displaySyncStatusLine)

        val ready = AccountStateUi(
            loggedIn = true,
            serverUrl = "http://47.95.236.2:21116",
            username = "kong",
            syncedDeviceCount = 4,
            syncSummary = "已同步 4 台电脑 · 同账号免密已就绪",
        )
        assertEquals(false, ready.isLegacyServerMode)
        assertEquals("已同步 4 台电脑 · 同账号免密已就绪", ready.displaySyncStatusLine)
    }
}
