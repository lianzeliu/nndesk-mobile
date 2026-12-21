// @author kongweiguang
package com.nndesk.mobile.bridge

import com.nndesk.mobile.core.MobileAuthKind
import com.nndesk.mobile.core.MobileException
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
