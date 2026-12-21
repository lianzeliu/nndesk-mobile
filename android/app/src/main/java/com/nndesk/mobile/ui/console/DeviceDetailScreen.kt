// @author kongweiguang
package com.nndesk.mobile.ui.console

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.nndesk.mobile.bridge.ConsoleBridge
import com.nndesk.mobile.bridge.DeviceAppsSectionUi
import com.nndesk.mobile.bridge.DeviceCardUi
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.distinctUntilChanged
import com.nndesk.mobile.bridge.SessionLifecyclePhase
import com.nndesk.mobile.bridge.RemoteAppItemUi
import com.nndesk.mobile.bridge.RemotePowerCommand
import com.nndesk.mobile.bridge.SessionInteractionMode
import com.nndesk.mobile.bridge.requiresCredentialForQuickLaunch
import com.nndesk.mobile.theme.NnDeskTheme
import com.nndesk.mobile.ui.components.ConfirmActionDialog
import com.nndesk.mobile.ui.components.SingleInputDialog

/**
 * 指挥卡和管理菜单共享本机会话归属，所有远端动作经过同一授权入口。
 */
@Composable
internal fun DeviceDetailScreen(
    device: DeviceCardUi,
    appsSection: DeviceAppsSectionUi,
    activeSessionPeerName: String?,
    bridge: ConsoleBridge,
    onBack: () -> Unit,
    onEnterDesktop: (mode: SessionInteractionMode?, launchApp: RemoteAppItemUi?, pinOrPassword: String) -> Unit,
    onReturnActiveSession: () -> Unit,
    onOpenFileTransfer: (pinOrPassword: String) -> Unit,
    onOpenPortForward: (pinOrPassword: String) -> Unit,
    modifier: Modifier = Modifier,
    activeSessionEndpointId: String? = null,
    cachedCredential: String? = null,
    legacyServerMode: Boolean = false,
    onCacheCredential: (String) -> Unit = {},
) {
    val colors = NnDeskTheme.colors
    val activeSessionForThisPeer = device.ownsSession(activeSessionEndpointId)
    val reachable = device.reachable(activeSessionForThisPeer)
    val controller = if (activeSessionForThisPeer) bridge.activeSessionController() else null
    val phase = controller?.let { live ->
        remember(live) { live.state.map { it.phase }.distinctUntilChanged() }
            .collectAsStateWithLifecycle(initialValue = live.state.value.phase).value
    }
    val reusableSession = phase == SessionLifecyclePhase.STREAMING || phase == SessionLifecyclePhase.RECONNECTING
    val needsQuickLaunchCredential = requiresCredentialForQuickLaunch(
        device = device,
        cachedCredential = cachedCredential,
        hasActiveSession = reusableSession,
    )
    val reusableCredential = if (device.isSameAccountTrusted || reusableSession) {
        ""
    } else {
        cachedCredential.orEmpty().trim()
    }

    var showMoreDrawer by remember(device.deviceId) { mutableStateOf(false) }
    var showRenameDialog by remember(device.deviceId) { mutableStateOf(false) }
    var showDeleteConfirm by remember(device.deviceId, activeSessionForThisPeer) { mutableStateOf(false) }
    var showWolDialog by remember(device.deviceId) { mutableStateOf(false) }
    var pendingPowerConfirm by remember(device.deviceId, reachable) { mutableStateOf<RemotePowerCommand?>(null) }
    var pendingCredentialAction by remember(device.deviceId, device.endpointId, reachable) {
        mutableStateOf<PendingDeviceCredentialAction?>(null)
    }
    var offlineHint by remember(device.deviceId, reachable) { mutableStateOf<String?>(null) }

    /** 离线点击仍解释恢复条件，自定义路径管理不经过远端门禁。 */
    fun requireOnlineOrHint(featureName: String, action: () -> Unit) {
        if (reachable) {
            offlineHint = null
            action()
        } else {
            offlineHint = "「${device.name}」当前离线，无法打开$featureName"
        }
    }

    /** 统一凭据闭环：同账号信任/活跃会话/已缓存凭据直接执行，否则弹出凭据抽屉验证后再执行。 */
    fun runWithCredential(action: PendingDeviceCredentialAction) {
        if (needsQuickLaunchCredential) {
            pendingCredentialAction = action
        } else {
            dispatchCredentialAction(
                action = action,
                credential = reusableCredential,
                device = device,
                bridge = bridge,
                onEnterDesktop = onEnterDesktop,
                onOpenFileTransfer = onOpenFileTransfer,
                onOpenPortForward = onOpenPortForward,
            )
        }
    }

    Column(
        modifier = modifier
            .fillMaxSize()
            .background(colors.surfaceSubtle),
    ) {
        DeviceDetailTopBar(
            device = device,
            activeSession = activeSessionForThisPeer,
            onForgetCredential = if (!cachedCredential.isNullOrBlank()) ({ onCacheCredential("") }) else null,
            onBack = onBack,
            onRefreshAll = {
                bridge.refreshDevices()
                if (reachable) {
                    runWithCredential(PendingDeviceCredentialAction.RefreshApps)
                }
            },
            onRename = { showRenameDialog = true },
            onToggleFavorite = { bridge.setDeviceFavorite(device.deviceId, !device.favorite) },
            onConfigureWol = { showWolDialog = true },
            onDelete = { showDeleteConfirm = true },
        )

        androidx.compose.material3.HorizontalDivider(color = colors.border, thickness = 1.dp)
        if (!activeSessionForThisPeer && !activeSessionPeerName.isNullOrBlank()) {
            ActiveSessionReturnStrip(
                peerName = activeSessionPeerName,
                onReturnSession = onReturnActiveSession,
                onDisconnect = { bridge.disconnectAllSessions("detail_banner_disconnect") },
            )
        }

        BoxWithConstraints(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth(),
            contentAlignment = Alignment.TopCenter,
        ) {
            val isWideTablet = maxWidth >= 560.dp
            val contentMaxWidth = if (isWideTablet) 760.dp else NnDeskTheme.spacing.consoleMaxWidth
            val appGridCols = if (isWideTablet) 3 else 2

            Column(
                modifier = Modifier
                    .widthIn(max = contentMaxWidth)
                    .fillMaxSize()
                    .verticalScroll(rememberScrollState())
                    .windowInsetsPadding(WindowInsets.navigationBars)
                    .padding(horizontal = 16.dp, vertical = 10.dp),
                verticalArrangement = Arrangement.spacedBy(20.dp),
            ) {
                if (offlineHint != null) {
                    OfflineActionHintRow(
                        hint = offlineHint.orEmpty(),
                        onDismiss = { offlineHint = null },
                    )
                }

                DeviceCommandCard(device, reachable, activeSessionForThisPeer,
                    phase = phase,
                    onPrimary = {
                        when {
                            activeSessionForThisPeer -> onReturnActiveSession()
                            reachable -> runWithCredential(PendingDeviceCredentialAction.EnterDesktop(null, null))
                            device.canWakeOnLan -> bridge.wakeDevice(device.deviceId)
                        }
                    },
                    onSecondary = {
                        when {
                            activeSessionForThisPeer -> bridge.disconnectAllSessions("detail_disconnect")
                            reachable -> runWithCredential(PendingDeviceCredentialAction.EnterDesktop(SessionInteractionMode.VIEW_ONLY, null))
                            else -> showWolDialog = true
                        }
                    },
                )
                DeviceToolCards(reachable,
                    onFiles = { requireOnlineOrHint("文件传输") { runWithCredential(PendingDeviceCredentialAction.OpenFileTransfer) } },
                    onPorts = { requireOnlineOrHint("端口映射") { runWithCredential(PendingDeviceCredentialAction.OpenPortForward) } },
                    onPower = { showMoreDrawer = true },
                )
                QuickLaunchAppsSection(
                    endpointId = device.endpointId,
                    reachable = reachable,
                    columns = appGridCols,
                    section = appsSection,
                    autoRefreshOnAppear = !needsQuickLaunchCredential,
                    onRefreshApps = {
                        if (reachable) {
                            runWithCredential(PendingDeviceCredentialAction.RefreshApps)
                        } else {
                            offlineHint = "「${device.name}」当前离线，待电脑上线后即可刷新加载应用"
                        }
                    },
                    onLaunchApp = { app ->
                        requireOnlineOrHint("应用「${app.name}」") {
                            runWithCredential(PendingDeviceCredentialAction.EnterDesktop(mode = null, app = app))
                        }
                    },
                    onAddCustomApp = { name, path, args ->
                        bridge.addCustomRemoteApp(device.endpointId, name, path, args)
                    },
                    onRemoveCustomApp = { app ->
                        bridge.removeCustomRemoteApp(device.endpointId, app.executablePath)
                    },
                )
            }
        }
    }

    if (showMoreDrawer) {
        DeviceMoreActionsSheet(
            device = device,
            isOnline = reachable,
            onDismiss = { showMoreDrawer = false },
            onLockRemoteScreen = {
                showMoreDrawer = false
                requireOnlineOrHint("远程锁屏") {
                    runWithCredential(PendingDeviceCredentialAction.PowerAction(RemotePowerCommand.LOCK_SCREEN))
                }
            },
            onWakeOnLan = {
                showMoreDrawer = false
                bridge.wakeDevice(device.deviceId)
            },
            onConfigureWol = {
                showMoreDrawer = false
                showWolDialog = true
            },
            onRequestRestart = {
                showMoreDrawer = false
                requireOnlineOrHint("重启指令") {
                    pendingPowerConfirm = RemotePowerCommand.RESTART
                }
            },
            onRequestShutdown = {
                showMoreDrawer = false
                requireOnlineOrHint("关机指令") {
                    pendingPowerConfirm = RemotePowerCommand.SHUTDOWN
                }
            },
        )
    }

    if (showRenameDialog) {
        SingleInputDialog(
            title = "重命名电脑",
            initialValue = device.name,
            placeholder = "输入便于识别的备注名",
            onConfirm = { newName ->
                bridge.renameDevice(device.deviceId, newName)
                showRenameDialog = false
            },
            onDismiss = { showRenameDialog = false },
        )
    }

    if (showDeleteConfirm && !activeSessionForThisPeer) {
        ConfirmActionDialog(
            title = "删除设备",
            message = "确定将「${device.name}」从设备列表中移除吗？移除后仍可通过账号同步或协助口令重新添加。",
            confirmLabel = "删除",
            onConfirm = {
                showDeleteConfirm = false
                bridge.deleteDevice(device.deviceId)
                onBack()
            },
            onDismiss = { showDeleteConfirm = false },
        )
    }

    if (showWolDialog) {
        WolConfigurationDialog(
            device = device,
            onSave = { mac, broadcast ->
                bridge.configureDeviceWol(device.deviceId, mac, broadcast, device.wolPort)
                showWolDialog = false
            },
            onDismiss = { showWolDialog = false },
        )
    }

    pendingCredentialAction?.takeIf { reachable }?.let { action ->
        QuickLaunchCredentialSheet(
            deviceName = device.name,
            appName = (action as? PendingDeviceCredentialAction.EnterDesktop)?.app?.name.orEmpty(),
            initialCredential = cachedCredential.orEmpty(),
            actionTitle = action.confirmLabel(),
            legacyServerMode = legacyServerMode,
            onDismiss = { pendingCredentialAction = null },
            onConfirm = { enteredCredential ->
                onCacheCredential(enteredCredential)
                pendingCredentialAction = null
                dispatchCredentialAction(
                    action = action,
                    credential = enteredCredential,
                    device = device,
                    bridge = bridge,
                    onEnterDesktop = onEnterDesktop,
                    onOpenFileTransfer = onOpenFileTransfer,
                    onOpenPortForward = onOpenPortForward,
                )
            },
        )
    }

    pendingPowerConfirm?.let { cmd ->
        val actionText = if (cmd == RemotePowerCommand.RESTART) "重启" else "关闭"
        ConfirmActionDialog(
            title = "${actionText}远端电脑",
            message = "确定立即${actionText}「${device.name}」吗？远端未保存的工作可能会丢失。",
            confirmLabel = "确认$actionText",
            onConfirm = {
                pendingPowerConfirm = null
                requireOnlineOrHint(actionText) { runWithCredential(PendingDeviceCredentialAction.PowerAction(cmd)) }
            },
            onDismiss = { pendingPowerConfirm = null },
        )
    }
}

/** 设备详情页所有需要凭据鉴权的远端操作联合模型（桌面/应用/独立工具/刷新应用/远程电源）。 */
private sealed interface PendingDeviceCredentialAction {
    data class EnterDesktop(val mode: SessionInteractionMode?, val app: RemoteAppItemUi?) : PendingDeviceCredentialAction
    data object OpenFileTransfer : PendingDeviceCredentialAction
    data object OpenPortForward : PendingDeviceCredentialAction
    data object RefreshApps : PendingDeviceCredentialAction
    data class PowerAction(val command: RemotePowerCommand) : PendingDeviceCredentialAction

    fun confirmLabel(): String = when (this) {
        is EnterDesktop -> when {
            app != null -> "连接并启动"
            mode == SessionInteractionMode.VIEW_ONLY -> "进入观看模式"
            else -> "连接远程桌面"
        }
        OpenFileTransfer -> "连接并打开文件"
        OpenPortForward -> "连接并端口映射"
        RefreshApps -> "验证并刷新应用"
        is PowerAction -> "验证并执行指令"
    }
}

private fun dispatchCredentialAction(
    action: PendingDeviceCredentialAction,
    credential: String,
    device: DeviceCardUi,
    bridge: ConsoleBridge,
    onEnterDesktop: (SessionInteractionMode?, RemoteAppItemUi?, String) -> Unit,
    onOpenFileTransfer: (String) -> Unit,
    onOpenPortForward: (String) -> Unit,
) = when (action) {
    is PendingDeviceCredentialAction.EnterDesktop -> onEnterDesktop(action.mode, action.app, credential)
    PendingDeviceCredentialAction.OpenFileTransfer -> onOpenFileTransfer(credential)
    PendingDeviceCredentialAction.OpenPortForward -> onOpenPortForward(credential)
    PendingDeviceCredentialAction.RefreshApps -> bridge.refreshRemoteApps(device, credential)
    is PendingDeviceCredentialAction.PowerAction -> bridge.triggerRemotePower(device, action.command, credential)
}
