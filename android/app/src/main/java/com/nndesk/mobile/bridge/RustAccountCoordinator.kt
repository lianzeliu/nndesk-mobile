// @author kongweiguang
package com.nndesk.mobile.bridge

import com.nndesk.mobile.bridge.RustCoreMappers.readableError
import com.nndesk.mobile.bridge.RustCoreMappers.toUiAccount
import com.nndesk.mobile.core.MobileCoreRuntime
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/**
 * 自建 `nndesk-server` 账号探测、登录、注册、同步与吊销协调器，
 * 从 `RustMobileCoreBackend` 拆分以保持单文件清晰精简。
 */
internal class RustAccountCoordinator(
    private val runtime: MobileCoreRuntime,
    private val scope: CoroutineScope,
    private val state: MutableStateFlow<ConsoleUiState>,
    private val reloadSnapshot: (autoSelectFirstOnline: Boolean) -> Unit,
    private val emitBanner: (message: String, isError: Boolean) -> Unit,
    private val beforeRequest: suspend () -> Unit = {},
) {

    /** 异步探测自建服务器延迟与中继服务就绪状态。 */
    fun probeServer(serverUrl: String) {
        val clean = serverUrl.trim()
        if (clean.isEmpty()) {
            state.update {
                it.copy(account = it.account.copy(probeMessage = "请输入服务器地址", probeLatencyMs = null))
            }
            return
        }
        state.update { it.copy(account = it.account.copy(probing = true, probeMessage = null)) }
        scope.launch {
            runCatching { beforeRequest(); runtime.probeServer(clean) }
                .onSuccess { probe ->
                    state.update {
                        it.copy(
                            account = it.account.copy(
                                serverUrl = clean,
                                probing = false,
                                probeLatencyMs = probe.latencyMs,
                                probeRelayReady = probe.relayUrl != null,
                                probeMessage = "连通正常 · ${probe.latencyMs} ms（${probe.relayStatus}）",
                                errorMessage = null,
                            ),
                        )
                    }
                }
                .onFailure { err ->
                    state.update {
                        it.copy(
                            account = it.account.copy(
                                probing = false,
                                probeLatencyMs = null,
                                probeMessage = "探测失败：${readableError(err)}",
                            ),
                        )
                    }
                }
        }
    }

    /** 登录自建服务器并同步受控主机列表。 */
    fun loginAccount(serverUrl: String, username: String, password: String) {
        state.update { it.copy(account = it.account.copy(authenticating = true, errorMessage = null)) }
        scope.launch {
            runCatching { beforeRequest(); runtime.loginAccount(serverUrl.trim(), username.trim(), password) }
                .onSuccess { snap ->
                    state.update { it.copy(account = snap.toUiAccount(it.account)) }
                    reloadSnapshot(true)
                    emitBanner("登录成功，已同步 ${snap.syncedHostCount} 台受控电脑", false)
                }
                .onFailure { err ->
                    // 登录后同步失败时会话已建立：先刷新账号态再保留错误，不假装未登录。
                    val snap = runtime.accountSnapshot()
                    state.update {
                        it.copy(
                            account = snap.toUiAccount(it.account)
                                .copy(authenticating = false, errorMessage = readableError(err)),
                        )
                    }
                }
        }
    }

    /** 注册自建服务器账号并自动完成登录与同步。 */
    fun registerAccount(
        serverUrl: String,
        username: String,
        password: String,
        inviteCode: String?,
    ) {
        state.update { it.copy(account = it.account.copy(authenticating = true, errorMessage = null)) }
        scope.launch {
            runCatching {
                beforeRequest(); runtime.registerAccount(serverUrl.trim(), username.trim(), password, inviteCode)
            }.onSuccess { snap ->
                state.update { it.copy(account = snap.toUiAccount(it.account)) }
                reloadSnapshot(true)
                emitBanner("注册并登录成功", false)
            }.onFailure { err ->
                val snap = runtime.accountSnapshot()
                state.update {
                    it.copy(
                        account = snap.toUiAccount(it.account)
                            .copy(authenticating = false, errorMessage = readableError(err)),
                    )
                }
            }
        }
    }

    /** 手动拉取最新同账号受控电脑列表。 */
    fun syncAccountDevices() {
        state.update { it.copy(account = it.account.copy(syncing = true, errorMessage = null)) }
        scope.launch {
            runCatching { beforeRequest(); runtime.syncAccountDevices() }
                .onSuccess {
                    reloadSnapshot(false)
                    emitBanner("已同步最新电脑列表", false)
                }
                .onFailure { err ->
                    state.update { it.copy(account = it.account.copy(syncing = false)) }
                    emitBanner(readableError(err), true)
                }
        }
    }

    /** 退出登录并从服务端解绑本手机免密信任凭证。 */
    fun logoutAccount() {
        scope.launch {
            runCatching { runtime.logoutAccount() }
                .onSuccess {
                    reloadSnapshot(true)
                    emitBanner("已退出登录并从服务端解绑本机免密信任", false)
                }
                .onFailure { emitBanner(readableError(it), true) }
        }
    }
}
