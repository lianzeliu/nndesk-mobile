// @author kongweiguang
package com.nndesk.mobile.bridge

import android.os.Handler
import android.view.Choreographer
import android.view.Surface
import com.nndesk.mobile.core.MobileAuthKind
import com.nndesk.mobile.core.MobileConnectRequest
import com.nndesk.mobile.core.MobileDeviceOs
import com.nndesk.mobile.core.MobileDiagHealthLevel
import com.nndesk.mobile.core.MobileHostCapabilities
import com.nndesk.mobile.core.MobileInteractionMode
import com.nndesk.mobile.core.MobileLinkDiagnosis
import com.nndesk.mobile.core.MobileLinkPathMode
import com.nndesk.mobile.core.MobileLinkQualityVerdict
import com.nndesk.mobile.core.MobileLinkRootCause
import com.nndesk.mobile.core.MobileMouseButton
import com.nndesk.mobile.core.MobileNatTopologyKind
import com.nndesk.mobile.core.MobilePeerNetEnv
import com.nndesk.mobile.core.MobilePowerAction
import com.nndesk.mobile.core.MobileQualityPreset
import com.nndesk.mobile.core.MobileRemoteAppItem
import com.nndesk.mobile.core.MobileRemoteSessionInterface
import com.nndesk.mobile.core.MobileSessionListener
import com.nndesk.mobile.core.MobileSessionPhase
import com.nndesk.mobile.core.MobileSessionSnapshot
import com.nndesk.mobile.core.MobileTelemetry
import com.nndesk.mobile.core.MobileTransportPath
import com.nndesk.mobile.core.MobileVideoFrameSink
import com.nndesk.mobile.service.AudioHardware
import com.nndesk.mobile.service.CaptureSource
import com.nndesk.mobile.service.PlaybackSink
import com.nndesk.mobile.service.SessionAudioPump
import com.nndesk.mobile.ui.session.PostCompositionFramePump
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.mockito.ArgumentMatchers.any
import org.mockito.Mockito.doAnswer
import org.mockito.Mockito.mock
import org.mockito.Mockito.`when`

/**
 * 针对真实 [RustSessionControllerAdapter] 的终态死句柄重连与代次守卫 JVM 单元测试：
 * 1. 会话进入 `FAILED` 终态时立即销毁死句柄（`disconnect` + `close`）并清零 `activeNativeHandleOrNull()`；
 * 2. 点击失败卡「重新连接」用上次 [MobileConnectRequest] 走全新建连，绝不对已关闭死句柄空调 `reconnect()`；
 * 3. 旧代次监听器的迟到 `FAILED` 快照被代次守卫静默丢弃，不会污染新代次活跃会话；
 * 4. 活跃句柄调用 `reconnect()` 抛出取消异常时同样自动降级走全新建连。
 */
class RustSessionReconnectTest {

    @Test
    fun `failed phase retires dead handle and reconnect opens fresh session with generation guard`() {
        val sessions = CopyOnWriteArrayList<FakeCoreSession>()
        val listeners = CopyOnWriteArrayList<MobileSessionListener>()
        val connectRequests = CopyOnWriteArrayList<MobileConnectRequest>()
        val detachedHandles = CopyOnWriteArrayList<Long>()
        val fgStates = CopyOnWriteArrayList<Boolean>()

        val request = sampleConnectRequest()
        val adapter = RustSessionControllerAdapter(
            runtime = null,
            connectRequest = request,
            initialDisplayName = "Work-PC",
            initialDeviceId = "dev-1",
            defaultLandscape = true,
            clipboardBridge = null,
            onForegroundStateChanged = { active, _, _ -> fgStates += active },
            onSessionClosed = {},
            connectSessionFn = { req, listener ->
                connectRequests += req
                listeners += listener
                FakeCoreSession(handle = 100L + sessions.size + 1).also { sessions += it }
            },
            attachVideoSurfaceFn = { _, _, _, _ -> 1L },
            detachVideoSurfaceFn = { detachedHandles += it },
            audioPump = SessionAudioPump(
                pullPlaybackPcm16 = { _, _, _ -> 0 },
                pushMicPcm16 = { _, _, _ -> false },
                hardware = NoOpHardware,
            ),
        )

        try {
            waitUntil { adapter.state.value.phase == SessionLifecyclePhase.STREAMING }
            assertEquals(1, sessions.size)
            val firstSession = sessions[0]
            val firstListener = listeners[0]
            assertEquals(101L, adapter.activeNativeHandleOrNull())

            // 1. 推送 FAILED 终态快照 -> 立即销毁死句柄，activeNativeHandle 归零，前台服务下线
            firstListener.onSessionSnapshotChanged(sampleSnapshot(MobileSessionPhase.FAILED))
            waitUntil { firstSession.closedCount.get() == 1 && firstSession.disconnectReasons.contains("terminal_failed") }
            assertEquals(SessionLifecyclePhase.FAILED, adapter.state.value.phase)
            assertNull(adapter.activeNativeHandleOrNull())
            assertTrue(detachedHandles.contains(101L))
            assertEquals(false, fgStates.last())

            // 2. 点击失败卡片「重新连接」-> 用上次参数走全新建连，绝不对死句柄调 reconnect()
            adapter.reconnect()
            waitUntil { sessions.size == 2 && adapter.state.value.phase == SessionLifecyclePhase.STREAMING }
            assertEquals("死句柄绝不可被空调 reconnect()", 0, firstSession.reconnectCalls.get())
            assertEquals(2, connectRequests.size)
            assertEquals(request, connectRequests[1])
            assertEquals(102L, adapter.activeNativeHandleOrNull())

            // 3. 旧代次监听器的迟到 FAILED 回调必须被 connectGeneration 守卫丢弃
            firstListener.onSessionSnapshotChanged(sampleSnapshot(MobileSessionPhase.FAILED))
            firstListener.onSessionError("stale error from dead session")
            assertEquals(SessionLifecyclePhase.STREAMING, adapter.state.value.phase)
            assertEquals(102L, adapter.activeNativeHandleOrNull())
            assertNull(adapter.state.value.bannerMessage)

            // 4. 活跃句柄调用 reconnect() 抛异常（模拟底层 cancelled）-> 自动回退为全新建连
            sessions[1].failReconnect = true
            adapter.reconnect()
            waitUntil { sessions.size == 3 && adapter.state.value.phase == SessionLifecyclePhase.STREAMING }
            assertEquals(1, sessions[1].reconnectCalls.get())
            assertEquals(103L, adapter.activeNativeHandleOrNull())

            // 5. 主动提权请求透传与 HostServiceTakeover 回执闭环
            listeners[2].onSystemControlAck("InputElevationRequired", accepted = false, detail = null)
            assertTrue(adapter.state.value.inputElevationRequired)
            adapter.requestInputElevation()
            waitUntil { sessions[2].elevationCalls.get() == 1 }
            assertTrue(adapter.state.value.inputElevationPending)
            listeners[2].onSystemControlAck("HostServiceTakeover", accepted = true, detail = null)
            assertFalse(adapter.state.value.inputElevationRequired)
            assertFalse(adapter.state.value.inputElevationPending)

            // 6. 先验证旧版主机（supportsMobileViewportFit = false）严格拦截零发包，再升格 v3 主机验证 FIFO 保序与链路诊断
            listeners[2].onSessionSnapshotChanged(sampleSnapshot(MobileSessionPhase.STREAMING, supportsWindowFit = false))
            assertFalse(adapter.state.value.capabilities.supportsMobileViewportFit)
            adapter.setMobileWindowFit(true, 412, 915, 275, false)
            adapter.adjustRemoteFontZoom(1)
            assertFalse(adapter.state.value.mobileWindowFitEnabled)
            assertEquals(0, sessions[2].windowFitCalls.get())
            assertTrue(sessions[2].fontZoomDeltas.isEmpty())

            listeners[2].onSessionSnapshotChanged(sampleSnapshot(MobileSessionPhase.STREAMING, supportsWindowFit = true))
            assertTrue(adapter.state.value.capabilities.supportsMobileViewportFit)
            adapter.setMobileWindowFit(true, 412, 915, 275, false)
            val expectedOrder = listOf(1, 1, -1, 0, 1, 0, -1, 0)
            expectedOrder.forEach { adapter.adjustRemoteFontZoom(it) }
            adapter.restoreAllRemoteWindows()
            adapter.runLinkDiagnosis()
            waitUntil {
                sessions[2].windowFitCalls.get() == 1 &&
                    sessions[2].fontZoomDeltas == expectedOrder &&
                    sessions[2].restoreAllCalls.get() == 1 &&
                    adapter.state.value.linkDiagnosis?.headline == "直连顺畅"
            }
        } finally {
            adapter.disconnect()
        }
    }

    /** 验证只读观看授权（`grantedFullControl=false`）与本地 `VIEW_ONLY` 严格拦截模式解锁与远端变更，且 FFI 失败回刷真实快照。 */
    @Test
    fun `enforces view only mutation gate and rolls back optimistic toggles on ffi failure`() {
        val listeners = CopyOnWriteArrayList<MobileSessionListener>()
        val session = FakeCoreSession(handle = 201L)
        val adapter = RustSessionControllerAdapter(
            runtime = null,
            connectRequest = sampleConnectRequest(),
            initialDisplayName = "Work-PC",
            initialDeviceId = "dev-2",
            defaultLandscape = true,
            clipboardBridge = null,
            onForegroundStateChanged = { _, _, _ -> },
            onSessionClosed = {},
            connectSessionFn = { _, listener ->
                listeners += listener
                session
            },
            attachVideoSurfaceFn = { _, _, _, _ -> 1L },
            detachVideoSurfaceFn = {},
            audioPump = SessionAudioPump({ _, _, _ -> 0 }, { _, _, _ -> false }, hardware = NoOpHardware),
        )
        try {
            waitUntil { adapter.state.value.phase == SessionLifecyclePhase.STREAMING }

            // 1. 只读授权：强制锁定 VIEW_ONLY，拦截切回操控并提示，拦截单窗自适应与虚拟屏变更
            listeners[0].onSessionSnapshotChanged(
                sampleSnapshot(MobileSessionPhase.STREAMING, grantedFullControl = false),
            )
            assertFalse(adapter.state.value.grantedFullControl)
            assertEquals(SessionInteractionMode.VIEW_ONLY, adapter.state.value.interactionMode)
            assertFalse(adapter.state.value.canMutateRemote)
            adapter.setInteractionMode(SessionInteractionMode.POINTER)
            assertEquals(SessionInteractionMode.VIEW_ONLY, adapter.state.value.interactionMode)
            assertTrue(adapter.state.value.bannerMessage.orEmpty().contains("只读观看"))
            adapter.setMobileWindowFit(true, 412, 915, 275, false)
            adapter.attachVirtualDisplay(1920, 1080, 60)
            assertEquals(0, session.windowFitCalls.get())
            assertEquals(0, session.virtualDisplayCalls.get())

            // 2. 恢复完整授权但本地切为 VIEW_ONLY：仍拦截单窗自适应，切回 POINTER 后放行
            listeners[0].onSessionSnapshotChanged(
                sampleSnapshot(MobileSessionPhase.STREAMING, grantedFullControl = true),
            )
            adapter.setInteractionMode(SessionInteractionMode.VIEW_ONLY)
            assertFalse(adapter.state.value.canMutateRemote)
            adapter.setMobileWindowFit(true, 412, 915, 275, false)
            assertEquals(0, session.windowFitCalls.get())

            // 3. FFI 失败回刷真实快照：乐观开启单窗自适应与麦克风失败后自动回滚开关并保留错误提示
            adapter.setInteractionMode(SessionInteractionMode.POINTER)
            session.failWindowFit = true
            session.failMic = true
            adapter.setMobileWindowFit(true, 412, 915, 275, false)
            waitUntil {
                !adapter.state.value.mobileWindowFitEnabled &&
                    adapter.state.value.bannerMessage == "窗口适配发送失败"
            }
            adapter.setMicPassthrough(true)
            waitUntil {
                !adapter.state.value.micPassthroughEnabled &&
                    adapter.state.value.bannerMessage == "麦克风开启失败"
            }
        } finally {
            adapter.disconnect()
        }
    }

    /** doFrame 采样后即使新帧 release，旧 cutoff 仍只提交旧水位；detach 使凭据失效。 */
    @Test
    fun `surface slot preserves captured release cutoff and clears on detach`() {
        val surface = mock(Surface::class.java)
        `when`(surface.isValid).thenReturn(true)
        val session = mock(MobileRemoteSessionInterface::class.java)
        `when`(session.nativeHandle()).thenReturn(99L)
        val commits = CopyOnWriteArrayList<Triple<Long, Long, Long>>()
        var releaseWatermark = 1L
        val slot = SessionSurfaceSlot(
            attachVideoSurfaceFn = { _, _, _, _ -> 41L },
            detachVideoSurfaceFn = {},
            captureSurfaceReleaseWatermarkFn = { _, _ -> releaseWatermark },
            commitSurfacePresentationFn = { handle, generation, cutoff ->
                commits += Triple(handle, generation, cutoff)
                true
            },
        )
        slot.setSession(session)

        assertTrue(slot.attach(surface, 1920, 1080))
        val firstCutoff = requireNotNull(slot.capturePresentationCutoff())
        assertEquals(1L, firstCutoff.releaseWatermark)
        releaseWatermark = 2L
        val secondCutoff = requireNotNull(slot.capturePresentationCutoff())
        assertEquals(2L, secondCutoff.releaseWatermark)
        assertTrue(commits.isEmpty())

        assertTrue(slot.commitPresentation(firstCutoff))
        assertTrue(slot.commitPresentation(secondCutoff))
        assertEquals(
            listOf(Triple(99L, 41L, 1L), Triple(99L, 41L, 2L)),
            commits,
        )

        slot.detach()
        assertFalse(slot.commitPresentation(secondCutoff))
        assertEquals(2, commits.size)
    }

    /** doFrame 采样后新 release 不得被已经投入主队列的 commitAction 提前排空。 */
    @Test
    fun `choreographer cutoff keeps release after doFrame pending`() {
        val choreographer = mock(Choreographer::class.java)
        val handler = mock(Handler::class.java)
        val frameCallbacks = CopyOnWriteArrayList<Choreographer.FrameCallback>()
        val commitActions = CopyOnWriteArrayList<Runnable>()
        doAnswer { invocation ->
            frameCallbacks += invocation.getArgument<Choreographer.FrameCallback>(0)
            null
        }.`when`(choreographer).postFrameCallback(any(Choreographer.FrameCallback::class.java))
        doAnswer { invocation ->
            commitActions += invocation.getArgument<Runnable>(0)
            true
        }.`when`(handler).post(any(Runnable::class.java))

        var releaseWatermark = 1L
        val pendingReleases = CopyOnWriteArrayList<Long>().apply { add(1L) }
        val committed = CopyOnWriteArrayList<Long>()
        val pump = PostCompositionFramePump(
            choreographer = choreographer,
            handler = handler,
            captureCutoff = { SurfacePresentationCutoff(99L, 41L, releaseWatermark) },
            onCommit = { cutoff ->
                val eligible = pendingReleases.filter { it <= cutoff.releaseWatermark }
                pendingReleases.removeAll(eligible)
                committed.addAll(eligible)
            },
        )

        pump.start()
        assertEquals(1, frameCallbacks.size)
        frameCallbacks.last().doFrame(0L)
        assertEquals(1, commitActions.size)

        // N+1 在 doFrame 与 commitAction之间 release，旧 action只能提交 N。
        releaseWatermark = 2L
        pendingReleases += 2L
        commitActions.removeAt(0).run()
        assertEquals(listOf(1L), committed)
        assertEquals(listOf(2L), pendingReleases)

        frameCallbacks.last().doFrame(0L)
        assertEquals(1, commitActions.size)
        commitActions.removeAt(0).run()
        assertEquals(listOf(1L, 2L), committed)
        assertTrue(pendingReleases.isEmpty())
        pump.stop()
    }

    private fun waitUntil(timeoutMs: Long = 2_000L, predicate: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000L
        while (System.nanoTime() < deadline) {
            if (predicate()) return
            Thread.sleep(10L)
        }
        assertTrue("等待异步条件超时", predicate())
    }

    private fun sampleConnectRequest() = MobileConnectRequest(
        ticketOrEndpoint = "ep-test-1",
        deviceId = "dev-1",
        directAddrs = listOf("192.168.1.10:19190", "203.0.113.5:19190"),
        relayUrl = "https://relay.example.com/",
        authKind = MobileAuthKind.TRUSTED_PEER,
        credential = "",
        initialInteractionMode = MobileInteractionMode.MOUSE_POINTER,
        qualityPreset = MobileQualityPreset.AUTO,
        targetFps = 60,
        audioEnabled = false,
        maxScreenFps = 120,
    )

    private fun sampleSnapshot(
        phase: MobileSessionPhase,
        supportsWindowFit: Boolean = true,
        grantedFullControl: Boolean = true,
    ) = MobileSessionSnapshot(
        sessionId = "sid-1",
        phase = phase,
        reconnectAttempt = 0,
        targetEndpoint = "ep-test-1",
        remoteHostName = "Work-PC",
        remoteOs = MobileDeviceOs.WINDOWS,
        grantedFullControl = grantedFullControl,
        interactionMode = MobileInteractionMode.MOUSE_POINTER,
        qualityPreset = MobileQualityPreset.AUTO,
        targetFps = 60,
        videoWidth = 1920,
        videoHeight = 1080,
        activeDisplayId = 0,
        displays = emptyList(),
        adaptiveDisplayEnabled = false,
        adaptiveVirtualDisplayId = null,
        forceRelay = false,
        localAudioMuted = true,
        micPassthroughEnabled = false,
        hostAudioMuted = false,
        privacyCurtainEnabled = false,
        autoLockOnDisconnect = false,
        capabilities = MobileHostCapabilities(
            supportsPrivacyScreen = true,
            supportsHostMute = true,
            supportsVirtualDisplay = true,
            supportsCtrlAltDel = true,
            supportsSystemAudio = true,
            supportsClipboard = true,
            supportsMicPassthrough = true,
            supportsDisplayScaleSwitch = true,
            supportsMobileViewportFit = supportsWindowFit,
            missingPermissions = emptyList(),
        ),
        telemetry = MobileTelemetry(
            pathKind = MobileTransportPath.DIRECT_LAN,
            rttMs = 6,
            fps = 60f,
            bitrateKbps = 4500,
            encodeMs = 2f,
            decodeMs = 2f,
            frameDelayMs = 8f,
            packetLossPct = 0f,
            codecName = "HEVC",
            hwAccelerated = true,
        ),
        adjustmentReasons = emptyList(),
        lastError = null,
    )

    private object NoOpHardware : AudioHardware {
        override fun openTrack(sampleRate: Int, framesPer10ms: Int): PlaybackSink? = null
        override fun openRecord(sampleRate: Int, framesPer10ms: Int): CaptureSource? = null
    }

    private inner class FakeCoreSession(private val handle: Long) : MobileRemoteSessionInterface, AutoCloseable {
        val reconnectCalls = AtomicInteger(0)
        val elevationCalls = AtomicInteger(0)
        val closedCount = AtomicInteger(0)
        val windowFitCalls = AtomicInteger(0)
        val virtualDisplayCalls = AtomicInteger(0)
        val fontZoomDeltas = CopyOnWriteArrayList<Int>()
        val restoreAllCalls = AtomicInteger(0)
        val diagnoseCalls = AtomicInteger(0)
        val disconnectReasons = CopyOnWriteArrayList<String>()
        @Volatile var failReconnect = false
        @Volatile var failWindowFit = false
        @Volatile var failMic = false

        override fun nativeHandle(): Long = handle
        override fun sessionMediaHandle(): ULong = handle.toULong()
        override fun snapshot(): MobileSessionSnapshot = sampleSnapshot(MobileSessionPhase.STREAMING)
        override suspend fun reconnect(): MobileSessionSnapshot {
            reconnectCalls.incrementAndGet()
            if (failReconnect) throw IllegalStateException("cancelled")
            return sampleSnapshot(MobileSessionPhase.STREAMING)
        }
        override suspend fun disconnect(reason: String) { disconnectReasons += reason }
        override fun close() { closedCount.incrementAndGet() }
        override suspend fun requestInputElevation() { elevationCalls.incrementAndGet() }
        override suspend fun setMobileWindowFit(enabled: Boolean, canvasWidthPt: Int, canvasHeightPt: Int, devicePixelRatioX100: Int, isTablet: Boolean) {
            windowFitCalls.incrementAndGet()
            if (failWindowFit) throw IllegalStateException("窗口适配发送失败")
        }
        override suspend fun adjustRemoteFontZoom(delta: Int) { fontZoomDeltas += delta }
        override suspend fun restoreAllRemoteWindows() { restoreAllCalls.incrementAndGet() }
        override suspend fun listRemoteAppsV2(): List<MobileRemoteAppItem> = emptyList()
        override suspend fun diagnoseSessionLink(): MobileLinkDiagnosis {
            diagnoseCalls.incrementAndGet()
            val env = MobilePeerNetEnv(
                natKind = MobileNatTopologyKind.CONE,
                natLabelZh = "锥型 NAT",
                hasGlobalIpv6 = true,
                tunInterface = null,
                proxyDetected = false,
                hwEncode = true,
                captureBackend = "dxgi",
                missingPermissions = emptyList(),
            )
            return MobileLinkDiagnosis(
                cause = MobileLinkRootCause.DIRECT_HEALTHY,
                level = MobileDiagHealthLevel.GOOD,
                qualityVerdict = MobileLinkQualityVerdict.GOOD,
                headline = "直连顺畅",
                detail = "局域网直连正常",
                suggestGuides = false,
                pathMode = MobileLinkPathMode.LAN,
                remoteAddr = "192.168.1.10:19190",
                localAddr = "192.168.1.20:54321",
                rttAvgMs = 6,
                rttMinMs = 5,
                rttMaxMs = 9,
                jitterMs = 1,
                uplinkMbps = 95f,
                downlinkMbps = 140f,
                lossPercent = 0f,
                localEnv = env,
                remoteEnv = env,
                clashMihomoRules = "  - PROCESS-NAME,nndesk-desktop.exe,DIRECT",
                clashFakeIpFilter = "  - '*.nndesk.local'",
                surgeRules = "PROCESS-NAME,nndesk-desktop,DIRECT",
                singBoxRules = "{}",
                aiAgentPrompt = "agent prompt",
                aiChatPrompt = "chat prompt",
            )
        }
        override fun attachVideoSink(sink: MobileVideoFrameSink) = Unit
        override fun detachSurface() = Unit
        override fun detachVideoSink() = Unit
        override fun notifyVideoFrameRendered(displayId: Int, frameSeq: ULong, connectionGeneration: ULong) = Unit
        override suspend fun createVirtualDisplay(width: Int, height: Int, refreshHz: Int) {
            virtualDisplayCalls.incrementAndGet()
        }
        override suspend fun launchRemoteApp(app: MobileRemoteAppItem) = Unit
        override suspend fun listRemoteApps(): List<MobileRemoteAppItem> = emptyList()
        override fun releaseAllModifiers() = Unit
        override suspend fun removeVirtualDisplay(displayId: Int) = Unit
        override suspend fun requestIdr() = Unit
        override suspend fun sendClipboardText(text: String) = Unit
        override fun sendHidKey(hidUsage: Int, pressed: Boolean, modifiersMask: Int) = Unit
        override fun sendKeyCombo(hidUsages: List<Int>) = Unit
        override fun sendMouseButton(button: MobileMouseButton, pressed: Boolean, displayId: Int, xUnit: Float?, yUnit: Float?) = Unit
        override fun sendMouseMoveNorm(displayId: Int, xNorm: Int, yNorm: Int) = Unit
        override fun sendMouseMoveUnit(displayId: Int, xUnit: Float, yUnit: Float) = Unit
        override fun sendMouseRelative(dx: Int, dy: Int) = Unit
        override fun sendMouseWheel(deltaX: Int, deltaY: Int, highResolution: Boolean) = Unit
        override suspend fun sendPowerAction(action: MobilePowerAction) = Unit
        override fun sendText(text: String) = Unit
        override suspend fun setAdaptiveMobileDisplay(enabled: Boolean, phoneWidthPx: Int, phoneHeightPx: Int, refreshHz: Int) = Unit
        override suspend fun setAutoLockOnDisconnect(enabled: Boolean) = Unit
        override fun setControlInteractionMode(mode: MobileInteractionMode) = Unit
        override suspend fun setDisplayDpiScale(displayId: Int, scalePercent: Int) = Unit
        override suspend fun setForceRelay(enabled: Boolean) = Unit
        override suspend fun setHostAudioMuted(muted: Boolean) = Unit
        override suspend fun setLocalAudioMuted(muted: Boolean) = Unit
        override suspend fun setMicPassthrough(enabled: Boolean) {
            if (failMic) throw IllegalStateException("麦克风开启失败")
        }
        override suspend fun setPrivacyCurtain(enabled: Boolean) = Unit
        override suspend fun setStreamQuality(preset: MobileQualityPreset, targetFps: Int) = Unit
        override suspend fun switchDisplay(displayId: Int) = Unit
    }
}
