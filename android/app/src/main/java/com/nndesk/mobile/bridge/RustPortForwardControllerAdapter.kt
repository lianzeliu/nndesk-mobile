// @author kongweiguang
package com.nndesk.mobile.bridge

import android.content.Context
import android.content.Intent
import android.net.Uri
import com.nndesk.mobile.bridge.RustCoreMappers.readableError
import com.nndesk.mobile.bridge.RustCoreMappers.resolveAuthKind
import com.nndesk.mobile.bridge.RustCoreMappers.toUiCheck
import com.nndesk.mobile.bridge.RustCoreMappers.toUiTunnel
import com.nndesk.mobile.core.MobileCoreRuntime
import com.nndesk.mobile.core.MobilePortForwardClient
import com.nndesk.mobile.core.MobilePortForwardListener
import com.nndesk.mobile.core.MobilePortForwardTunnel
import com.nndesk.mobile.core.MobileToolTarget
import com.nndesk.mobile.service.ClipboardBridge
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/**
 * 直连 Rust `MobilePortForwardClient`（Plane 3 本地 TCP 端口映射）的生产环境控制器：
 * 1. 自动优先复用活跃远控会话句柄，未开桌面时自动建立免视频轻量 QUIC 连接；
 * 2. 支持 `<1024` 特权端口与本地占用冲突实时探测推荐；
 * 3. 关闭页面或移除规则时立即释放手机 `127.0.0.1` 监听 Socket，零后台残留。
 */
internal class RustPortForwardControllerAdapter(
    private val appContext: Context,
    private val runtime: MobileCoreRuntime,
    private val target: MobileToolTarget,
    peerName: String,
    private val onConnectionFailure: (Throwable) -> Unit = {},
    private val clipboardBridge: ClipboardBridge,
) : PortForwardController, MobilePortForwardListener {

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val closed = AtomicBoolean(false)
    private val clientReady = CompletableDeferred<MobilePortForwardClient?>()

    @Volatile
    private var client: MobilePortForwardClient? = null

    private val _state = MutableStateFlow(
        PortForwardUiState(
            peerName = peerName,
            endpointId = target.ticketOrEndpoint,
            connecting = true,
        ),
    )
    override val state: StateFlow<PortForwardUiState> = _state.asStateFlow()

    init {
        scope.launch {
            runCatching {
                runtime.openPortForwardClient(target, this@RustPortForwardControllerAdapter)
            }.onSuccess { pfClient ->
                if (closed.get()) {
                    runCatching { pfClient.closeClient() }
                    runCatching { pfClient.close() }
                    clientReady.complete(null)
                    return@onSuccess
                }
                client = pfClient
                clientReady.complete(pfClient)
                val initial = runCatching { pfClient.listTunnels().map { it.toUiTunnel() } }
                    .getOrDefault(emptyList())
                _state.update {
                    it.copy(
                        connecting = false,
                        tunnels = initial,
                        errorMessage = null,
                    )
                }
            }.onFailure { err ->
                onConnectionFailure(err)
                clientReady.complete(null)
                _state.update {
                    it.copy(
                        connecting = false,
                        errorMessage = readableError(err),
                    )
                }
            }
        }
    }

    override fun checkLocalPort(preferredPort: Int): LocalPortCheckUi {
        val checked = runCatching {
            val activeClient = client
            if (activeClient != null) {
                activeClient.checkLocalPort(preferredPort).toUiCheck()
            } else {
                runtime.checkLocalTcpPort(preferredPort).toUiCheck()
            }
        }.getOrElse { err ->
            LocalPortCheckUi(
                requestedPort = preferredPort,
                available = false,
                suggestedPort = PortForwardPresetUi.defaultSuggestedLocalPort(preferredPort),
                reason = readableError(err),
            )
        }
        _state.update { it.copy(lastPortCheck = checked) }
        return checked
    }

    override fun suggestLocalPort(remotePort: Int): Int =
        runCatching {
            val activeClient = client
            if (activeClient != null) {
                activeClient.suggestLocalPort(remotePort)
            } else {
                val preferred = PortForwardPresetUi.defaultSuggestedLocalPort(remotePort)
                runtime.checkLocalTcpPort(preferred).suggestedPort
            }
        }.getOrDefault(PortForwardPresetUi.defaultSuggestedLocalPort(remotePort))

    override fun addTunnel(
        name: String,
        localPort: Int,
        remoteHost: String,
        remotePort: Int,
    ) {
        val cleanHost = remoteHost.trim().ifEmpty { PortForwardPresetUi.DEFAULT_LOOPBACK_HOST }
        val cleanName = name.trim().ifEmpty { "转发 $cleanHost:$remotePort" }
        _state.update { it.copy(submitting = true, errorMessage = null) }

        scope.launch {
            val c = client ?: clientReady.await()
            if (c == null || closed.get()) {
                _state.update {
                    it.copy(
                        submitting = false,
                        errorMessage = it.errorMessage ?: "端口映射连接尚未就绪，请检查远端主机在线状态",
                    )
                }
                return@launch
            }
            runCatching {
                c.addTunnel(cleanName, localPort, cleanHost, remotePort)
            }.onSuccess { created ->
                val list = runCatching { c.listTunnels().map { it.toUiTunnel() } }
                    .getOrElse { listOf(created.toUiTunnel()) }
                _state.update {
                    it.copy(
                        submitting = false,
                        tunnels = list,
                        lastPortCheck = null,
                        statusMessage = "已开启本地映射 127.0.0.1:${created.localPort} → ${created.remoteHost}:${created.remotePort}",
                        errorMessage = null,
                    )
                }
            }.onFailure { err ->
                val portProbe = runCatching { c.checkLocalPort(localPort).toUiCheck() }.getOrNull()
                _state.update {
                    it.copy(
                        submitting = false,
                        lastPortCheck = portProbe ?: it.lastPortCheck,
                        errorMessage = readableError(err),
                    )
                }
            }
        }
    }

    override fun setTunnelEnabled(ruleId: String, enabled: Boolean) {
        val c = client ?: return
        scope.launch {
            runCatching { c.setTunnelEnabled(ruleId, enabled) }
                .onSuccess {
                    val list = c.listTunnels().map { it.toUiTunnel() }
                    _state.update { it.copy(tunnels = list, errorMessage = null) }
                }
                .onFailure { err ->
                    _state.update { it.copy(errorMessage = readableError(err)) }
                }
        }
    }

    override fun removeTunnel(ruleId: String) {
        val c = client ?: return
        val existing = _state.value.tunnels.find { it.ruleId == ruleId }
        scope.launch {
            runCatching { c.removeTunnel(ruleId) }
                .onSuccess {
                    val list = c.listTunnels().map { it.toUiTunnel() }
                    _state.update {
                        it.copy(
                            tunnels = list,
                            statusMessage = existing?.let { t -> "已断开映射 127.0.0.1:${t.localPort}" } ?: it.statusMessage,
                            errorMessage = null,
                        )
                    }
                }
                .onFailure { err ->
                    _state.update { it.copy(errorMessage = readableError(err)) }
                }
        }
    }

    override fun refreshTunnels() {
        val c = client ?: return
        scope.launch {
            runCatching { c.listTunnels().map { it.toUiTunnel() } }
                .onSuccess { list ->
                    _state.update { it.copy(tunnels = list, connecting = false, errorMessage = null) }
                }
                .onFailure { err ->
                    _state.update { it.copy(errorMessage = readableError(err)) }
                }
        }
    }

    override fun copyLocalAddress(tunnel: PortForwardTunnelUi) {
        val text = if (tunnel.supportsBrowserPreview) {
            tunnel.browserPreviewUrl
        } else {
            tunnel.localEndpointText
        }
        copyText("本地访问地址", text)
    }

    override fun copyText(label: String, text: String) {
        if (text.isBlank()) return
        clipboardBridge.writeLocalText(label, text)
        _state.update { it.copy(statusMessage = "已复制$label：$text", errorMessage = null) }
    }

    override fun openInBrowser(tunnel: PortForwardTunnelUi) {
        val url = tunnel.browserPreviewUrl
        runCatching {
            val viewIntent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            appContext.startActivity(viewIntent)
            _state.update { it.copy(statusMessage = "正在浏览器打开 $url", errorMessage = null) }
        }.onFailure {
            clipboardBridge.writeLocalText("本地预览网址", url)
            _state.update {
                it.copy(statusMessage = "未检测到可用浏览器，已复制 $url", errorMessage = null)
            }
        }
    }

    override fun dismissMessage() {
        _state.update { it.copy(statusMessage = null, errorMessage = null) }
    }

    override fun close() {
        if (!closed.compareAndSet(false, true)) return
        val c = client
        client = null
        if (!clientReady.isCompleted) {
            clientReady.complete(null)
        }
        CoroutineScope(Dispatchers.IO).launch {
            runCatching { c?.closeClient() }
            runCatching { c?.close() }
            scope.cancel()
        }
    }

    override fun onTunnelsUpdated(tunnels: List<MobilePortForwardTunnel>) {
        if (closed.get()) return
        val mapped = tunnels.map { it.toUiTunnel() }
        _state.update { it.copy(tunnels = mapped, connecting = false) }
    }
}

/**
 * 构造供文件传输、端口映射与快速启动共用的 [MobileToolTarget]，优先复用已建立的远控会话连接，
 * 并完整透传已匹配设备的全部直连地址与单设备 `relayUrl`。
 */
internal fun createMobileToolTarget(
    endpointOrTicket: String,
    pinOrPassword: String,
    activeSession: RustSessionControllerAdapter?,
    devices: List<DeviceCardUi>,
    deviceId: String? = null,
): MobileToolTarget {
    val reuseHandle = if (
        activeSession != null && activeSession.state.value.hasLiveOwnership &&
        activeSession.state.value.endpointId.equals(endpointOrTicket, ignoreCase = true)
    ) {
        activeSession.activeNativeHandleOrNull()
    } else {
        null
    }
    val savedCard = devices.find {
        (deviceId == null || it.deviceId == deviceId) && it.endpointId.equals(endpointOrTicket, ignoreCase = true)
    }
    return MobileToolTarget(
        activeSessionHandle = reuseHandle,
        ticketOrEndpoint = endpointOrTicket.trim(),
        deviceId = savedCard?.deviceId,
        directAddrs = savedCard?.lanAddresses.orEmpty(),
        relayUrl = savedCard?.relayUrl?.trim()?.ifEmpty { null },
        authKind = resolveAuthKind(pinOrPassword),
        credential = pinOrPassword.trim(),
    )
}
