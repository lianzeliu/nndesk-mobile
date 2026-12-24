// @author kongweiguang
package com.nndesk.mobile.service

import android.content.Context
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Handler
import android.os.HandlerThread
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * 基于 `ConnectivityManager.NetworkCallback` 的实时网络切换监听器。
 *
 * 设计原因：
 * - Android 11+ 限制了底层 Netlink `RTM_GETLINK` 枚举网卡权限，当手机发生 Wi-Fi ↔ 5G 蜂窝切换或重获本地 IP 时，
 *   由系统级回调第一时间主动通知 Rust 内核平滑重连；
 * - 切网过程中 `onLost` → `onAvailable` → `onCapabilitiesChanged` → `onLinkPropertiesChanged` 会在数百毫秒内连发：
 *   `onLost` 瞬间新网络尚未就绪，绝不盲目触发 `force_rebind`；对就绪网络事件执行 350ms 防抖合并，
 *   避免并发重绑互相打断刚建好的端点。
 */
class NetworkChangeMonitor(
    context: Context,
    private val onNetworkTopologyChanged: () -> Unit,
) {
    private val connectivityManager =
        context.applicationContext.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager

    private val _wifiConnected = MutableStateFlow(queryWifiConnected())
    val wifiConnected: StateFlow<Boolean> = _wifiConnected.asStateFlow()

    private val lock = Any()
    private var debounceThread: HandlerThread? = null
    private var debounceHandler: Handler? = null
    private val pendingDispatch = Runnable {
        if (registered) {
            onNetworkTopologyChanged()
        }
    }

    @Volatile
    private var registered = false

    @Volatile
    private var lastSignature: String = ""

    private val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            dispatchIfChanged(
                network,
                connectivityManager?.getNetworkCapabilities(network),
                connectivityManager?.getLinkProperties(network),
            )
        }

        override fun onCapabilitiesChanged(
            network: Network,
            networkCapabilities: NetworkCapabilities,
        ) {
            dispatchIfChanged(
                network,
                networkCapabilities,
                connectivityManager?.getLinkProperties(network),
            )
        }

        override fun onLinkPropertiesChanged(network: Network, linkProperties: LinkProperties) {
            dispatchIfChanged(
                network,
                connectivityManager?.getNetworkCapabilities(network),
                linkProperties,
            )
        }

        override fun onLost(network: Network) {
            _wifiConnected.value = queryWifiConnected()
            // 仅标记当前网络已丢失并取消未发出的旧防抖任务，不在无网间隙盲目触发端点重绑；
            // 一旦新网络（5G/Wi-Fi）就绪，紧随其后的 onAvailable / onLinkPropertiesChanged 会触发一次干净重绑。
            synchronized(lock) {
                lastSignature = "lost:${network.networkHandle}"
                debounceHandler?.removeCallbacks(pendingDispatch)
            }
        }
    }

    /**
     * 启动默认网络变更订阅（幂等防重入）。
     */
    fun start() {
        synchronized(lock) {
            if (registered) return
            val cm = connectivityManager ?: return
            val thread = HandlerThread("nndesk-net-monitor").apply { start() }
            val handler = Handler(thread.looper)
            debounceThread = thread
            debounceHandler = handler
            registered = true
            runCatching {
                cm.registerDefaultNetworkCallback(callback)
                _wifiConnected.value = queryWifiConnected()
            }.onFailure {
                registered = false
                debounceHandler = null
                debounceThread = null
                thread.quitSafely()
            }
        }
    }

    /**
     * 取消注册网络回调并回收防抖后台线程。
     */
    fun stop() {
        synchronized(lock) {
            if (!registered) return
            registered = false
            lastSignature = ""
            debounceHandler?.removeCallbacks(pendingDispatch)
            debounceHandler = null
            debounceThread?.quitSafely()
            debounceThread = null
            val cm = connectivityManager ?: return
            runCatching {
                cm.unregisterNetworkCallback(callback)
            }
        }
    }

    private fun dispatchIfChanged(
        network: Network,
        caps: NetworkCapabilities?,
        linkProps: LinkProperties?,
    ) {
        val hasWifi = caps?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true
        val hasCell = caps?.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) == true
        val hasEth = caps?.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) == true
        val iface = linkProps?.interfaceName.orEmpty()
        val routableAddrs = linkProps?.linkAddresses
            ?.mapNotNull { it.address }
            ?.filter { !it.isLoopbackAddress && !it.isLinkLocalAddress }
            .orEmpty()
        // 同一网卡切网时 Android 常先拿到 IPv4、0.5~1s 后再补发 SLAAC/临时 IPv6；
        // 若已有 IPv4 仅追踪 IPv4 变更（纯 IPv6 网络再回退追踪 IPv6），避免同一次切网触发两次重绑。
        val ipv4Addrs = routableAddrs.filterIsInstance<java.net.Inet4Address>()
        val addrs = (ipv4Addrs.ifEmpty { routableAddrs })
            .mapNotNull { it.hostAddress }
            .sorted()
            .joinToString(",")
        _wifiConnected.value = hasWifi

        val gateways = linkProps?.routes?.mapNotNull { it.gateway?.hostAddress }?.sorted()
            ?.joinToString(",").orEmpty()
        val signature =
            "${network.networkHandle}|w=$hasWifi|c=$hasCell|e=$hasEth|if=$iface|ip=$addrs|gw=$gateways"
        synchronized(lock) {
            val previous = lastSignature
            lastSignature = signature
            if (previous.isNotEmpty() && previous != signature) {
                debounceHandler?.removeCallbacks(pendingDispatch)
                debounceHandler?.postDelayed(pendingDispatch, DEBOUNCE_DELAY_MS)
            }
        }
    }

    private fun queryWifiConnected(): Boolean {
        val cm = connectivityManager ?: return false
        val net = cm.activeNetwork ?: return false
        val caps = cm.getNetworkCapabilities(net) ?: return false
        return caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)
    }

    companion object {
        private const val DEBOUNCE_DELAY_MS = 350L
    }
}
