// @author kongweiguang
package com.nndesk.mobile.service

import android.content.Context
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Handler
import android.os.Looper
import java.net.Inet4Address
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * 基于 `ConnectivityManager.NetworkCallback` 的实时网络切换监听器。
 *
 * 设计原因：Android 11+ 限制了底层 Netlink `RTM_GETLINK` 枚举网卡权限，
 * 当手机发生 Wi-Fi ↔ 5G 蜂窝切换或重获本地 IP 时，由系统级回调第一时间主动通知 Rust 内核平滑重连。
 */
class NetworkChangeMonitor(
    context: Context,
    private val onNetworkTopologyChanged: () -> Unit,
) {
    private val connectivityManager =
        context.applicationContext.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager

    private val _wifiConnected = MutableStateFlow(queryWifiConnected())
    val wifiConnected: StateFlow<Boolean> = _wifiConnected.asStateFlow()

    @Volatile
    private var registered = false

    @Volatile
    private var lastSignature: String = ""

    // 切网时系统连发多次回调：防抖合并，突发只通知内核一轮。
    private val debounceHandler = Handler(Looper.getMainLooper())
    private val dispatchRunnable = Runnable { onNetworkTopologyChanged() }

    private fun scheduleDispatch() {
        debounceHandler.removeCallbacks(dispatchRunnable)
        debounceHandler.postDelayed(dispatchRunnable, 800L)
    }

    private val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            dispatchIfChanged(network, connectivityManager?.getNetworkCapabilities(network), null)
        }

        override fun onCapabilitiesChanged(
            network: Network,
            networkCapabilities: NetworkCapabilities,
        ) {
            dispatchIfChanged(network, networkCapabilities, null)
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
            lastSignature = "lost:${network.networkHandle}"
            scheduleDispatch()
        }
    }

    /**
     * 启动默认网络变更订阅（幂等防重入）。
     */
    fun start() {
        if (registered) return
        val cm = connectivityManager ?: return
        runCatching {
            cm.registerDefaultNetworkCallback(callback)
            registered = true
            _wifiConnected.value = queryWifiConnected()
        }
    }

    /**
     * 取消注册网络回调。
     */
    fun stop() {
        if (!registered) return
        val cm = connectivityManager ?: return
        runCatching {
            cm.unregisterNetworkCallback(callback)
        }
        registered = false
        debounceHandler.removeCallbacks(dispatchRunnable)
    }

    private fun dispatchIfChanged(
        network: Network,
        caps: NetworkCapabilities?,
        linkProps: LinkProperties?,
    ) {
        val hasWifi = caps?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true
        val hasCell = caps?.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) == true
        val hasEth = caps?.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) == true
        // onAvailable/onCapabilitiesChanged 不带 LinkProperties，主动补查，
        // 否则签名里 iface 时有时无会误判变化；地址/网关进签名才能发现
        // 同一 Wi-Fi 重连换 IP 这类 networkHandle 不变的切换。
        val props = linkProps ?: connectivityManager?.getLinkProperties(network)
        val iface = props?.interfaceName.orEmpty()
        // 只取 IPv4 主地址：IPv6 临时地址轮换频繁，进签名会误触发重绑。
        val addrs = props?.linkAddresses
            ?.filter { it.address is Inet4Address }
            ?.map { it.toString() }?.sorted()?.joinToString(",").orEmpty()
        val gateways = props?.routes?.mapNotNull { it.gateway?.hostAddress }?.sorted()
            ?.joinToString(",").orEmpty()
        _wifiConnected.value = hasWifi

        val signature =
            "${network.networkHandle}|w=$hasWifi|c=$hasCell|e=$hasEth|if=$iface|addrs=$addrs|gw=$gateways"
        val previous = lastSignature
        lastSignature = signature
        if (previous.isNotEmpty() && previous != signature) {
            scheduleDispatch()
        }
    }

    private fun queryWifiConnected(): Boolean {
        val cm = connectivityManager ?: return false
        val net = cm.activeNetwork ?: return false
        val caps = cm.getNetworkCapabilities(net) ?: return false
        return caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)
    }
}
