// @author kongweiguang
package com.nndesk.mobile.bridge

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DeviceAccessTest {
    private val device = DeviceCardUi(deviceId = "desk", endpointId = "Node", name = "Studio")

    /** 离线发现记录只认指向本设备的活跃会话，另一台设备的连接不能打开门禁。 */
    @Test fun staleHeartbeatUsesOnlyMatchingSession() {
        assertTrue(device.ownsSession("node"))
        assertFalse(device.ownsSession("other"))
        assertFalse(device.ownsSession(null))
        assertTrue(device.reachable(activeSessionForThisPeer = true))
        assertFalse(device.reachable(activeSessionForThisPeer = false))
        assertTrue(
            device.copy(reachability = DeviceReachability.ONLINE)
                .reachable(activeSessionForThisPeer = false),
        )
    }

    /** 认证失败只撤销此次提交的凭据，迟到的旧错误不覆盖新凭据。 */
    @Test fun rejectedRequestEvictsOnlySubmittedCredential() {
        val cache = DeviceCredentialCache()
        val other = device.copy(deviceId = "other")
        cache.remember(device, "old")
        cache.remember(other, "old")
        cache.rejected("desk", "node", "old", IllegalStateException("network timeout"))
        assertEquals(2, cache.credentials.value.size)
        cache.remember(device, "new")
        cache.rejected("desk", "node", "old", IllegalArgumentException("验证码错误"))
        assertEquals("new", cache.credentials.value["desk" to "node"])
        cache.rejected("desk", "NODE", "new", IllegalArgumentException("验证码错误"))
        assertEquals(mapOf(("other" to "node") to "old"), cache.credentials.value)
        assertTrue(isDeviceAuthenticationError(IllegalArgumentException("验证码已过期")))
        cache.retain(listOf(other.copy(endpointId = "replaced")))
        assertTrue(cache.credentials.value.isEmpty())
    }

    /** 别名接管：旧卡消失、同自定义 ID 新卡出现时密码迁移；无接替者回收。 */
    @Test fun credentialMigratesToSameAliasReplacement() {
        val cache = DeviceCredentialCache()
        val old = device.copy(customAlias = "666")
        cache.remember(old, "secret")
        val replacement = device.copy(deviceId = "new-desk", endpointId = "new-node", customAlias = "666")
        cache.retain(listOf(replacement))
        assertEquals(mapOf(("new-desk" to "new-node") to "secret"), cache.credentials.value)
        cache.retain(listOf(replacement.copy(deviceId = "x", endpointId = "y", customAlias = "777")))
        assertTrue(cache.credentials.value.isEmpty())
    }
}
