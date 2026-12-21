// @author kongweiguang
package com.nndesk.mobile

import android.app.Application
import android.content.Context
import com.nndesk.mobile.bridge.AndroidConsoleBridge
import com.nndesk.mobile.bridge.ConsoleBridge
import com.nndesk.mobile.service.ClipboardBridge
import com.nndesk.mobile.service.KeystoreMasterKeyProvider
import com.nndesk.mobile.service.NetworkChangeMonitor
import com.nndesk.mobile.service.SafUriFileBridge

/**
 * NNDesk Android 应用级单例入口：初始化硬件密钥库、网络切换监听器与全局桥接门面。
 */
class NnDeskApplication : Application() {

    lateinit var consoleBridge: ConsoleBridge
        private set

    private var networkChangeMonitor: NetworkChangeMonitor? = null

    override fun onCreate() {
        super.onCreate()
        runCatching {
            com.nndesk.mobile.core.NnDeskNativeBridge.ensureInitialized(this)
        }

        val keyProvider = KeystoreMasterKeyProvider(filesDir)
        val clipboardBridge = ClipboardBridge(this)
        val safUriBridge = SafUriFileBridge(this)

        val runtimeBridge = AndroidConsoleBridge(
            appContext = this,
            keyProvider = keyProvider,
            clipboardBridge = clipboardBridge,
            safUriBridge = safUriBridge,
        )
        consoleBridge = runtimeBridge

        networkChangeMonitor = NetworkChangeMonitor(
            context = this,
            onNetworkTopologyChanged = runtimeBridge::onSystemNetworkChanged,
        ).also { it.start() }
    }

    override fun onTerminate() {
        networkChangeMonitor?.stop()
        super.onTerminate()
    }

    companion object {
        /**
         * 从任意 Android [Context] 获取 [NnDeskApplication] 实例。
         */
        fun from(context: Context): NnDeskApplication =
            context.applicationContext as NnDeskApplication
    }
}
