// @author kongweiguang
package com.nndesk.mobile.ui.console

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Devices
import androidx.compose.material.icons.outlined.PersonOutline
import androidx.compose.material.icons.outlined.SwapHoriz
import androidx.compose.material.icons.rounded.Devices
import androidx.compose.material.icons.rounded.Link
import androidx.compose.material.icons.rounded.Person
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.SwapHoriz
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.nndesk.mobile.bridge.ConnectSessionParams
import com.nndesk.mobile.bridge.ConsoleBridge
import com.nndesk.mobile.bridge.DiscoverySourceUi
import com.nndesk.mobile.bridge.DeviceAppsSectionUi
import com.nndesk.mobile.theme.NnDeskTheme
import com.nndesk.mobile.ui.components.NnDeskBrandMark
import com.nndesk.mobile.ui.components.StableTopBanner

/**
 * 底部三栏主控台枚举。
 */
enum class ConsoleTab(
    val label: String,
    val selectedIcon: ImageVector,
    val unselectedIcon: ImageVector,
) {
    DEVICES("设备", Icons.Rounded.Devices, Icons.Outlined.Devices),
    ASSIST("远程协助", Icons.Rounded.SwapHoriz, Icons.Outlined.SwapHoriz),
    PROFILE("我的", Icons.Rounded.Person, Icons.Outlined.PersonOutline),
}

/**
 * 竖屏底部三栏主控台与独立设备详情页编排宿主：
 * 设备列表点击任意电脑平滑切入全屏 [DeviceDetailScreen]，保留 `rememberSaveable` 使从文件传输/端口映射返回后原地停留在该设备详情页。
 */
@Composable
fun ConsoleRootScreen(
    bridge: ConsoleBridge,
    onNavigateToSession: (ConnectSessionParams) -> Unit,
    onReturnActiveSession: () -> Unit,
    onNavigateToFileTransfer: (endpointOrTicket: String, peerName: String, pinOrPassword: String, deviceId: String) -> Unit,
    onNavigateToPortForward: (endpointOrTicket: String, peerName: String, pinOrPassword: String, deviceId: String) -> Unit = { _, _, _, _ -> },
    modifier: Modifier = Modifier,
) {
    val state by bridge.state.collectAsStateWithLifecycle()
    val colors = NnDeskTheme.colors
    val spacing = NnDeskTheme.spacing
    val durationMs = NnDeskTheme.motion.transitionDurationMs

    var currentTab by rememberSaveable { mutableStateOf(ConsoleTab.DEVICES) }
    var selectedDetailDeviceId by rememberSaveable { mutableStateOf<String?>(null) }
    var assistTargetDraft by rememberSaveable { mutableStateOf("") }
    var assistPinDraft by rememberSaveable { mutableStateOf("") }
    var assistHintNameDraft by rememberSaveable { mutableStateOf<String?>(null) }
    // 当前账号内存凭据缓存（设备和规范化端点共同索引），避免同会话反复弹窗且不落盘明文密码。
    val cachedDeviceCredentials by bridge.deviceCredentials.credentials.collectAsStateWithLifecycle()

    val detailDevice = selectedDetailDeviceId?.let { targetId ->
        state.devices.find { it.deviceId == targetId || it.endpointId == targetId }
    }

    LaunchedEffect(selectedDetailDeviceId, detailDevice) {
        if (selectedDetailDeviceId != null && detailDevice == null) {
            selectedDetailDeviceId = null
        }
    }

    val showingDetail = currentTab == ConsoleTab.DEVICES && detailDevice != null
    BackHandler(enabled = showingDetail) {
        selectedDetailDeviceId = null
    }

    Box(modifier = modifier.fillMaxSize()) {
        AnimatedContent(
            targetState = detailDevice?.takeIf { currentTab == ConsoleTab.DEVICES },
            transitionSpec = {
                fadeIn(tween(durationMs)) togetherWith fadeOut(tween(durationMs))
            },
            contentKey = { it?.let { peer -> peer.deviceId to peer.endpointId } ?: "console-tabs" },
            label = "console-detail-switch",
            modifier = Modifier.fillMaxSize(),
        ) { activeDetail ->
            if (activeDetail != null) {
                val appsKey = activeDetail.endpointId.trim().lowercase()
                val credentialKey = activeDetail.deviceId to appsKey
                val appsSection = state.deviceApps[appsKey] ?: DeviceAppsSectionUi()
                DeviceDetailScreen(
                    device = activeDetail,
                    appsSection = appsSection,
                    activeSessionPeerName = state.activeSessionPeerName,
                    activeSessionEndpointId = state.activeSessionEndpointId,
                    cachedCredential = cachedDeviceCredentials[credentialKey],
                    legacyServerMode = state.account.isLegacyServerMode && activeDetail.discoverySource == DiscoverySourceUi.SAVED,
                    onCacheCredential = { cred ->
                        bridge.deviceCredentials.remember(activeDetail, cred)
                    },
                    bridge = bridge,
                    onBack = { selectedDetailDeviceId = null },
                    onEnterDesktop = { mode, launchApp, pinOrPassword ->
                        onNavigateToSession(
                            ConnectSessionParams(
                                targetTicketOrEndpoint = activeDetail.endpointId,
                                pinOrPassword = pinOrPassword,
                                deviceId = activeDetail.deviceId,
                                displayNameHint = activeDetail.name,
                                initialMode = mode,
                                initialLaunchApp = launchApp,
                            ),
                        )
                    },
                    onReturnActiveSession = onReturnActiveSession,
                    onOpenFileTransfer = { pinOrPassword ->
                        onNavigateToFileTransfer(activeDetail.endpointId, activeDetail.name, pinOrPassword, activeDetail.deviceId)
                    },
                    onOpenPortForward = { pinOrPassword ->
                        onNavigateToPortForward(activeDetail.endpointId, activeDetail.name, pinOrPassword, activeDetail.deviceId)
                    },
                )
            } else {
                Column(
                    modifier = Modifier
                        .fillMaxSize()
                        .background(colors.surfaceSubtle),
                ) {
                    ConsoleTopBar(
                        currentTab = currentTab,
                        refreshing = state.refreshingDevices,
                        onQuickAssistClick = { currentTab = ConsoleTab.ASSIST },
                        onRefreshClick = bridge::refreshDevices,
                    )

                    if (!state.activeSessionPeerName.isNullOrBlank()) {
                        ActiveSessionReturnStrip(
                            peerName = state.activeSessionPeerName.orEmpty(),
                            onReturnSession = onReturnActiveSession,
                            onDisconnect = { bridge.disconnectAllSessions("console_banner_disconnect") },
                        )
                    }

                    Box(
                        modifier = Modifier
                            .weight(1f)
                            .fillMaxWidth(),
                        contentAlignment = Alignment.TopCenter,
                    ) {
                        Box(
                            modifier = Modifier
                                .widthIn(max = spacing.consoleMaxWidth)
                                .fillMaxSize(),
                        ) {
                            when (currentTab) {
                                ConsoleTab.DEVICES -> DevicesTabScreen(
                                    state = state,
                                    onSwitchToAccount = { currentTab = ConsoleTab.PROFILE },
                                    onSwitchToAssist = { currentTab = ConsoleTab.ASSIST },
                                    onSelectDevice = { device ->
                                        selectedDetailDeviceId = device.deviceId
                                    },
                                )

                                ConsoleTab.ASSIST -> RemoteAssistTabScreen(
                                    state = state,
                                    bridge = bridge,
                                    targetText = assistTargetDraft,
                                    onTargetTextChange = { assistTargetDraft = it },
                                    pinText = assistPinDraft,
                                    onPinTextChange = { assistPinDraft = it },
                                    parsedHintName = assistHintNameDraft,
                                    onParsedHintNameChange = { assistHintNameDraft = it },
                                    onConnectTarget = { target, pin, hintName ->
                                        val cleanedPin = pin.trim()
                                        if (cleanedPin.isNotEmpty()) {
                                            val parsed = bridge.parseAssistInput(target)
                                            val epKey = (parsed.endpointId ?: target).trim().lowercase()
                                            val peer = state.devices.firstOrNull {
                                                epKey.isNotEmpty() && it.endpointId.equals(epKey, ignoreCase = true)
                                            }
                                            if (peer != null) {
                                                bridge.deviceCredentials.remember(peer, cleanedPin)
                                            }
                                        }
                                        onNavigateToSession(
                                            ConnectSessionParams(
                                                targetTicketOrEndpoint = target,
                                                pinOrPassword = pin,
                                                displayNameHint = hintName,
                                            ),
                                        )
                                    },
                                )

                                ConsoleTab.PROFILE -> ProfileSettingsTabScreen(
                                    state = state,
                                    bridge = bridge,
                                )
                            }
                        }
                    }

                    ConsoleBottomNavigationBar(
                        selectedTab = currentTab,
                        onSelectTab = { nextTab ->
                            currentTab = nextTab
                            if (nextTab != ConsoleTab.DEVICES) {
                                selectedDetailDeviceId = null
                            }
                        },
                    )
                }
            }
        }

        StableTopBanner(
            message = state.bannerMessage,
            isError = state.bannerIsError,
            onDismiss = bridge::dismissBanner,
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .windowInsetsPadding(WindowInsets.navigationBars)
                .widthIn(max = spacing.consoleMaxWidth)
                .padding(bottom = if (showingDetail) 12.dp else 72.dp),
        )
    }
}

/**
 * 极简 `56dp` 顶部品牌栏：左侧 `2B` 徽标与 `nnDesk` 品牌名，右侧口令快连与静默旋转刷新。
 */
@Composable
private fun ConsoleTopBar(
    currentTab: ConsoleTab,
    refreshing: Boolean,
    onQuickAssistClick: () -> Unit,
    onRefreshClick: () -> Unit,
) {
    val colors = NnDeskTheme.colors
    val spacing = NnDeskTheme.spacing
    val motionAllowed = NnDeskTheme.motionAllowed

    val spinAngle = if (refreshing && motionAllowed) {
        val transition = rememberInfiniteTransition(label = "refresh-spin")
        val angle by transition.animateFloat(
            initialValue = 0f,
            targetValue = 360f,
            animationSpec = infiniteRepeatable(
                animation = tween(durationMillis = 800, easing = LinearEasing),
                repeatMode = RepeatMode.Restart,
            ),
            label = "refresh-angle",
        )
        angle
    } else {
        0f
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(colors.sidebar)
            .windowInsetsPadding(WindowInsets.statusBars),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(spacing.topBarHeight)
                .padding(start = 16.dp, end = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(9.dp),
            ) {
                NnDeskBrandMark(size = 24.dp)
                Text(
                    text = "nnDesk",
                    style = NnDeskTheme.typography.heading.copy(fontSize = 18.sp),
                    color = colors.foreground,
                )
            }

            Row(verticalAlignment = Alignment.CenterVertically) {
                if (currentTab != ConsoleTab.ASSIST) {
                    Box(
                        modifier = Modifier
                            .defaultMinSize(
                                minWidth = spacing.minTouchTarget,
                                minHeight = spacing.minTouchTarget,
                            )
                            .clip(NnDeskTheme.shapes.ctrl)
                            .clickable(role = Role.Button, onClick = onQuickAssistClick),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            imageVector = Icons.Rounded.Link,
                            contentDescription = "口令快连",
                            tint = colors.muted,
                            modifier = Modifier.size(21.dp),
                        )
                    }
                }
                Box(
                    modifier = Modifier
                        .defaultMinSize(
                            minWidth = spacing.minTouchTarget,
                            minHeight = spacing.minTouchTarget,
                        )
                        .clip(NnDeskTheme.shapes.ctrl)
                        .clickable(role = Role.Button, onClick = onRefreshClick),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = Icons.Rounded.Refresh,
                        contentDescription = "刷新设备在线状态",
                        tint = colors.muted,
                        modifier = Modifier
                            .size(21.dp)
                            .rotate(spinAngle),
                    )
                }
            }
        }
        HorizontalDivider(thickness = 1.dp, color = colors.border)
    }
}

/**
 * 底部 `64dp` 三栏导航栏，选中态采用 `selected` 胶囊填充与字重对比。
 */
@Composable
private fun ConsoleBottomNavigationBar(
    selectedTab: ConsoleTab,
    onSelectTab: (ConsoleTab) -> Unit,
) {
    val colors = NnDeskTheme.colors
    val spacing = NnDeskTheme.spacing

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .background(colors.sidebar)
            .windowInsetsPadding(WindowInsets.navigationBars),
    ) {
        HorizontalDivider(thickness = 1.dp, color = colors.border)
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(spacing.bottomBarHeight)
                .padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            ConsoleTab.entries.forEach { tab ->
                val isSelected = tab == selectedTab
                Column(
                    modifier = Modifier
                        .weight(1f)
                        .defaultMinSize(minHeight = spacing.minTouchTarget)
                        .clip(NnDeskTheme.shapes.ctrl)
                        .clickable(role = Role.Tab) { onSelectTab(tab) }
                        .padding(vertical = 6.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.Center,
                ) {
                    Box(
                        modifier = Modifier
                            .clip(NnDeskTheme.shapes.pill)
                            .background(if (isSelected) colors.selected else colors.sidebar)
                            .padding(horizontal = 18.dp, vertical = 4.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            imageVector = if (isSelected) tab.selectedIcon else tab.unselectedIcon,
                            contentDescription = tab.label,
                            tint = if (isSelected) colors.accent else colors.muted,
                            modifier = Modifier.size(21.dp),
                        )
                    }
                    Text(
                        text = tab.label,
                        style = NnDeskTheme.typography.micro,
                        color = if (isSelected) colors.foreground else colors.muted,
                        modifier = Modifier.padding(top = 3.dp),
                    )
                }
            }
        }
    }
}
