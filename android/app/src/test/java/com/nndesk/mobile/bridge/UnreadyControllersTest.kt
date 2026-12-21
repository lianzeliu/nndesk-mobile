// @author kongweiguang
package com.nndesk.mobile.bridge

import android.content.Context
import android.content.SharedPreferences
import com.nndesk.mobile.service.ClipboardBridge
import com.nndesk.mobile.service.KeystoreMasterKeyProvider
import com.nndesk.mobile.service.SafUriFileBridge
import java.lang.reflect.Proxy
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.setMain
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.mockito.Mockito.mock
import org.mockito.Mockito.mockConstruction
import org.mockito.Mockito.`when`

@OptIn(ExperimentalCoroutinesApi::class)
class UnreadyControllersTest {
    private val dispatcher = StandardTestDispatcher()

    /** 让 JVM 测试中的主线程作用域使用可控队列。 */
    @Before
    fun installMainDispatcher() = Dispatchers.setMain(dispatcher)

    /** 恢复全局调度器，避免影响其他桥接测试。 */
    @After
    fun restoreMainDispatcher() = Dispatchers.resetMain()

    /** 暂停初始化队列，让真实桥接入口稳定处于冷启动窗口。 */
    private fun coldBridge(): AndroidConsoleBridge {
        val context = mock(Context::class.java)
        val preferences = mock(SharedPreferences::class.java)
        `when`(context.applicationContext).thenReturn(context)
        `when`(context.getSharedPreferences(org.mockito.ArgumentMatchers.anyString(), org.mockito.ArgumentMatchers.anyInt()))
            .thenReturn(preferences)
        return AndroidConsoleBridge(
            context, mock(KeystoreMasterKeyProvider::class.java),
            mock(ClipboardBridge::class.java), mock(SafUriFileBridge::class.java),
            initializationDispatcher = dispatcher,
        )
    }

    /** 首次点击只提示进度，就绪后撤下提示，下一次点击才允许导航。 */
    @Test
    fun controllerNavigationBecomesAvailableWhenInitializationCompletes() {
        mockConstruction(RustMobileCoreBackend::class.java) { backend, _ ->
            `when`(backend.state).thenReturn(MutableStateFlow(ConsoleUiState()))
        }.use { creations ->
            val bridge = coldBridge()
            assertFalse(bridge.prepareControllerOpen())
            assertFalse(bridge.prepareControllerOpen())
            assertTrue(!bridge.state.value.bannerMessage.isNullOrBlank())
            assertFalse(bridge.state.value.bannerIsError)
            dispatcher.scheduler.runCurrent()
            assertEquals(1, creations.constructed().size)
            assertTrue(bridge.prepareControllerOpen())
            assertNull(bridge.state.value.bannerMessage)
        }
    }

    /** 首次配置失败后必须能由原入口重试，不能复用只完成部分初始化的后端。 */
    @Test
    fun failedBackendSetupCanBeRetriedFromTheSameEntry() {
        mockConstruction(RustMobileCoreBackend::class.java) { backend, construction ->
            `when`(backend.state).thenReturn(MutableStateFlow(ConsoleUiState()))
            if (construction.count == 1) {
                // ArgumentMatchers.isA/any(Class) 运行时返回 null，只登记匹配器；
                // 直接传给 Kotlin 非空参数 syncPreferences 时，空检查会在 Mockito
                // 登记完桩之前抛 NPE，留下未完成桩污染后续测试
                // （UnfinishedStubbingException），且构造器初始化器抛错被
                // ensureBackendInitializedAsync 当成初始化失败吞掉，重试的第二次
                // 构造又撞上残留状态而没被计数。先把匹配器收进可空变量，
                // 再用真实实例兜底传参（mockito-kotlin 的 any() 同理），
                // 匹配语义仍由已登记的 isA 决定。
                val matcher: MobilePreferencesUi? =
                    org.mockito.ArgumentMatchers.isA(MobilePreferencesUi::class.java)
                org.mockito.Mockito.doAnswer { throw IllegalStateException("setup failed") }
                    .`when`(backend)
                    .syncPreferences(matcher ?: MobilePreferencesUi())
            }
        }.use { creations ->
            val bridge = coldBridge()
            dispatcher.scheduler.runCurrent()
            assertTrue(bridge.state.value.bannerIsError)
            assertFalse(bridge.prepareControllerOpen())
            assertFalse(bridge.state.value.bannerIsError)
            dispatcher.scheduler.runCurrent()
            assertEquals(2, creations.constructed().size)
            assertTrue(bridge.prepareControllerOpen())
            assertNull(bridge.state.value.bannerMessage)
        }
    }

    /** 断开失败会话时，既有订阅者应收到关闭状态，重复退出也安全。 */
    @Test
    fun remoteDisconnectClosesOnlyItsOwnFailedSession() {
        val bridge = coldBridge()
        val params = ConnectSessionParams("ep", deviceId = "device", displayNameHint = "peer")
        val session = bridge.openRemoteSession(params)
        val other = bridge.openRemoteSession(params)
        assertFalse(Proxy.isProxyClass(session.javaClass))
        val state = session.state
        val failed = state.value
        assertEquals(SessionLifecyclePhase.FAILED, failed.phase)
        assertEquals("device", failed.deviceId)
        assertEquals("ep", failed.endpointId)
        assertEquals("peer", failed.peerName)
        assertTrue(!failed.errorMessage.isNullOrBlank())
        assertEquals(bridge.state.value.bannerMessage, failed.errorMessage)
        session.sendText("input")
        session.reconnect()
        assertEquals(failed, state.value)
        session.disconnect()
        session.disconnect()
        assertEquals(failed.copy(phase = SessionLifecyclePhase.CLOSED), state.value)
        assertEquals(SessionLifecyclePhase.FAILED, other.state.value.phase)
    }

    /** 导航或传输操作不能把未连接的目录显示为已加载。 */
    @Test
    fun fileTransferKeepsDirectoryErrorAfterNavigationAndClose() {
        val files = coldBridge().openFileTransfer("ep", "peer")
        assertFalse(Proxy.isProxyClass(files.javaClass))
        val failed = files.state.value
        assertEquals("ep", failed.endpointId)
        assertEquals("peer", failed.peerName)
        assertTrue(!failed.directoryError.isNullOrBlank())
        files.navigateTo("/tmp")
        files.uploadUris(emptyList())
        files.dismissMessage()
        files.close()
        assertEquals(failed, files.state.value)
    }

    /** 任意端口都应返回预设建议及同一失败原因，不能启动监听。 */
    @Test
    fun portForwardUsesPresetWithoutOpeningTunnels() {
        val ports = coldBridge().openPortForward("ep", "peer")
        assertFalse(Proxy.isProxyClass(ports.javaClass))
        val failed = ports.state.value
        assertEquals("ep", failed.endpointId)
        assertEquals("peer", failed.peerName)
        val message = requireNotNull(failed.errorMessage)
        assertTrue(message.isNotBlank())
        for (port in listOf(0, 22, 43210, 65535)) {
            val suggested = PortForwardPresetUi.defaultSuggestedLocalPort(port)
            assertEquals(suggested, ports.suggestLocalPort(port))
            assertEquals(LocalPortCheckUi(port, false, suggested, message), ports.checkLocalPort(port))
        }
        ports.addTunnel(localPort = 8022, remotePort = 22)
        ports.refreshTunnels()
        ports.close()
        assertEquals(failed, ports.state.value)
    }
}
