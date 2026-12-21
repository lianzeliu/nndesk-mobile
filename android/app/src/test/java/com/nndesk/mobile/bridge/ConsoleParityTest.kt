// @author kongweiguang
package com.nndesk.mobile.bridge

import com.nndesk.mobile.bridge.RustCoreMappers.toUiCard
import com.nndesk.mobile.core.MobileAuthKind
import com.nndesk.mobile.core.MobileDeviceItem
import com.nndesk.mobile.core.MobileDeviceOs
import com.nndesk.mobile.core.MobileDeviceStatus
import com.nndesk.mobile.core.MobileDiscoverySource
import com.nndesk.mobile.core.MobileInteractionMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Android 与 iOS 对齐能力的纯逻辑单测：
 * 1. 私网/CGNAT/链路本地/ULA/fe80 vs 公网直连地址分类与标签格式；
 * 2. `DeviceCardUi`、`buildMobileConnectRequest`、`createMobileToolTarget` 完整保留并透传 `lanAddresses` 与 `relayUrl`；
 * 3. 设备详情远端操作同账号/活跃会话/缓存凭据直达与非信任设备弹窗鉴权判定。
 */
class ConsoleParityTest {

    /**
     * 验证 IPv4 私网（RFC1918、CGNAT 100.64/10、链路本地 169.254/16、回环）与边界公网地址分类准确。
     */
    @Test
    fun `classifies IPv4 private, CGNAT, link-local and public direct addresses accurately`() {
        val privateAddrs = listOf(
            "10.0.0.1",
            "10.255.255.254:11204",
            "172.16.0.1",
            "172.31.255.254:443",
            "192.168.0.1",
            "192.168.31.18:11204",
            "100.64.0.1",
            "100.127.255.254:11204",
            "169.254.1.10",
            "169.254.254.254:9000",
            "127.0.0.1:8080",
        )
        for (addr in privateAddrs) {
            assertEquals("Expected PRIVATE_LAN for $addr", DirectAddressScope.PRIVATE_LAN, classifyDirectAddress(addr))
            assertTrue("Expected private for $addr", isPrivateOrLocalDirectAddress(addr))
            assertEquals("LAN $addr", formatDeviceAddressLabel(addr))
        }

        val publicAddrs = listOf(
            "1.1.1.1",
            "8.8.8.8:443",
            "100.63.255.254",
            "100.128.0.1:11204",
            "172.15.255.254",
            "172.32.0.1",
            "192.167.1.1",
            "203.0.113.5:11204",
            "114.114.114.114",
        )
        for (addr in publicAddrs) {
            assertEquals("Expected PUBLIC_DIRECT for $addr", DirectAddressScope.PUBLIC_DIRECT, classifyDirectAddress(addr))
            assertFalse("Expected public for $addr", isPrivateOrLocalDirectAddress(addr))
            assertEquals("直连 $addr", formatDeviceAddressLabel(addr))
        }
        assertEquals("", formatDeviceAddressLabel("   "))
    }

    /**
     * 验证 IPv6 ULA（fc00::/7）、链路本地（fe80::/10 含 zone 后缀）、回环、IPv4 映射及公网 IPv6 分类准确。
     */
    @Test
    fun `classifies IPv6 ULA, link-local, loopback, IPv4-mapped and global addresses accurately`() {
        val privateIpv6 = listOf(
            "fc00::1",
            "[fd12:3456:789a::1]:11204",
            "fdff::abcd",
            "fe80::1",
            "fe80::1%wlan0",
            "[fe80::abcd:1234%eth0]:11204",
            "febf::1",
            "::1",
            "[::1]:11204",
            "::ffff:192.168.31.18",
            "[::ffff:100.64.1.2]:11204",
        )
        for (addr in privateIpv6) {
            assertEquals("Expected PRIVATE_LAN for $addr", DirectAddressScope.PRIVATE_LAN, classifyDirectAddress(addr))
            assertEquals("LAN $addr", formatDeviceAddressLabel(addr))
        }

        val publicIpv6 = listOf(
            "2408:8207::1",
            "[2606:4700:4700::1111]:443",
            "2001:db8::1",
            "fc::1",
            "fec0::1",
            "::ffff:203.0.113.9",
        )
        for (addr in publicIpv6) {
            assertEquals("Expected PUBLIC_DIRECT for $addr", DirectAddressScope.PUBLIC_DIRECT, classifyDirectAddress(addr))
            assertEquals("直连 $addr", formatDeviceAddressLabel(addr))
        }
    }

    /**
     * 验证 `MobileDeviceItem.toUiCard` 完整保留多条 `lanAddresses`、单设备 `relayUrl` 与 `sameAccountTrusted`，
     * 并由 `buildMobileConnectRequest` 与 `createMobileToolTarget` 原样透传至 Rust 内核请求。
     */
    @Test
    fun `preserves all lanAddresses and per-device relayUrl through mapper, connect request, and tool target`() {
        val coreItem = MobileDeviceItem(
            deviceId = "dev-multi-1",
            name = "Office-Workstation",
            customAlias = "666",
            endpointId = "abcdef1234567890abcdef12",
            shortEndpointId = "abcdef…ef12",
            os = MobileDeviceOs.WINDOWS,
            status = MobileDeviceStatus.ONLINE,
            discoverySource = MobileDiscoverySource.SAVED,
            favorite = true,
            lanAddresses = listOf(" 192.168.31.18:11204 ", "", "100.64.0.9:11204", "203.0.113.5:11204"),
            relayUrl = " https://relay.company.internal/ ",
            hasWol = true,
            wolMac = "AA:BB:CC:DD:EE:FF",
            wolBroadcast = "192.168.31.255",
            wolPort = 9,
            sameAccountTrusted = true,
            lastSeenUnixSecs = 1_733_500_000L,
        )

        val card = coreItem.toUiCard(activeEndpointId = null)
        val expectedAddrs = listOf("192.168.31.18:11204", "100.64.0.9:11204", "203.0.113.5:11204")
        assertEquals(expectedAddrs, card.lanAddresses)
        assertEquals("192.168.31.18:11204", card.lanAddress)
        assertEquals("https://relay.company.internal/", card.relayUrl)
        assertTrue(card.sameAccountTrusted)
        assertEquals("666", card.customAlias)
        assertEquals(DiscoverySourceUi.ACCOUNT_SYNC, card.discoverySource)

        val connectReq = buildMobileConnectRequest(
            params = ConnectSessionParams(
                targetTicketOrEndpoint = card.endpointId,
                pinOrPassword = "847291",
                deviceId = card.deviceId,
                displayNameHint = card.name,
                initialMode = SessionInteractionMode.SCROLL,
            ),
            matchedCard = card,
            preferences = MobilePreferencesUi(defaultAudioEnabled = true),
            maxScreenFps = 120,
        )
        assertEquals(expectedAddrs, connectReq.directAddrs)
        assertEquals("https://relay.company.internal/", connectReq.relayUrl)
        assertEquals(MobileAuthKind.TEMPORARY_PIN, connectReq.authKind)
        assertEquals("847291", connectReq.credential)
        assertEquals(MobileInteractionMode.TOUCH_SCROLL, connectReq.initialInteractionMode)
        assertEquals(60, connectReq.targetFps)
        assertEquals(120, connectReq.maxScreenFps)

        val toolTarget = createMobileToolTarget(
            endpointOrTicket = card.endpointId,
            pinOrPassword = "",
            activeSession = null,
            devices = listOf(card),
        )
        assertEquals(expectedAddrs, toolTarget.directAddrs)
        assertEquals("https://relay.company.internal/", toolTarget.relayUrl)
        assertEquals(MobileAuthKind.TRUSTED_PEER, toolTarget.authKind)

        // 空白 relayUrl 归一为 null
        val blankRelayCard = coreItem.copy(relayUrl = "   ").toUiCard(activeEndpointId = null)
        assertNull(blankRelayCard.relayUrl)
    }

    /**
     * 验证设备详情远端操作凭据弹窗判定：非同账号且无缓存凭据/活跃会话必须弹窗，其余场景保持直达。
     */
    @Test
    fun `gates device action credential prompt for untrusted devices while allowing direct access when trusted or cached`() {
        val untrustedSaved = DeviceCardUi(
            deviceId = "dev-saved-1",
            endpointId = "ep-saved-1",
            name = "Saved Host",
            reachability = DeviceReachability.ONLINE,
            discoverySource = DiscoverySourceUi.SAVED,
            sameAccountTrusted = false,
            activeSessionOpen = false,
        )
        val untrustedQuickAssist = untrustedSaved.copy(
            deviceId = "dev-lan-1",
            endpointId = "ep-lan-1",
            discoverySource = DiscoverySourceUi.QUICK_ASSIST,
        )
        val trustedByFlag = untrustedQuickAssist.copy(sameAccountTrusted = true)
        val trustedBySource = untrustedSaved.copy(discoverySource = DiscoverySourceUi.ACCOUNT_SYNC)

        assertTrue(untrustedSaved.ownsSession(untrustedSaved.endpointId.uppercase()))
        assertFalse(untrustedSaved.copy(activeSessionOpen = true).ownsSession(null))
        assertFalse(untrustedSaved.copy(activeSessionOpen = true).ownsSession(untrustedQuickAssist.endpointId))

        // 非同账号、无缓存凭据、无活跃会话 -> 必须弹密码/验证码抽屉
        assertTrue(requiresCredentialForDeviceAction(untrustedSaved, cachedCredential = null, hasActiveSession = false))
        assertTrue(requiresCredentialForDeviceAction(untrustedSaved, cachedCredential = "   ", hasActiveSession = false))
        assertTrue(requiresCredentialForDeviceAction(untrustedQuickAssist, cachedCredential = "", hasActiveSession = false))

        // 同账号已信任（显式标记或 ACCOUNT_SYNC 来源）-> 保持直达
        assertFalse(requiresCredentialForDeviceAction(trustedByFlag, cachedCredential = null, hasActiveSession = false))
        assertFalse(requiresCredentialForDeviceAction(trustedBySource, cachedCredential = null, hasActiveSession = false))

        // 已缓存非空凭据 -> 保持直达
        assertFalse(requiresCredentialForDeviceAction(untrustedSaved, cachedCredential = "847291", hasActiveSession = false))
        assertFalse(requiresCredentialForDeviceAction(untrustedQuickAssist, cachedCredential = "my-pass", hasActiveSession = false))

        // 当前已有指向该设备的活跃会话 -> 保持直达
        assertFalse(requiresCredentialForDeviceAction(untrustedSaved, cachedCredential = null, hasActiveSession = true))
        assertFalse(requiresCredentialForDeviceAction(untrustedSaved.copy(activeSessionOpen = true)))
    }
}
