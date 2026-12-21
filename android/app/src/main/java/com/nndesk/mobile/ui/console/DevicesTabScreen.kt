// @author kongweiguang
package com.nndesk.mobile.ui.console

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowRight
import androidx.compose.material.icons.rounded.Devices
import androidx.compose.material.icons.rounded.Star
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.nndesk.mobile.bridge.ConsoleUiState
import com.nndesk.mobile.bridge.DeviceCardUi
import com.nndesk.mobile.bridge.DeviceReachability
import com.nndesk.mobile.bridge.DiscoverySourceUi
import com.nndesk.mobile.bridge.formatDeviceAddressLabel
import com.nndesk.mobile.theme.NnDeskTheme
import com.nndesk.mobile.ui.components.AccentTagPill
import com.nndesk.mobile.ui.components.DeviceOsBadge
import com.nndesk.mobile.ui.components.OutlineActionButton
import com.nndesk.mobile.ui.components.PrimaryActionButton
import com.nndesk.mobile.ui.components.StatusPill

/**
 * Tab 1「设备」列表页：
 * - 非空态：清爽展示已绑定/同账号同步受控电脑卡片（点击任意电脑平滑进入独立设备详情页）；
 * - 空状态：修复首轮顶部大片空白失衡问题，使引导卡视觉重心自然舒展。
 */
@Composable
fun DevicesTabScreen(
    state: ConsoleUiState,
    onSwitchToAccount: () -> Unit,
    onSwitchToAssist: () -> Unit,
    onSelectDevice: (DeviceCardUi) -> Unit,
    modifier: Modifier = Modifier,
) {
    if (state.devices.isEmpty()) {
        EmptyDevicesBalancedView(
            onLoginServer = onSwitchToAccount,
            onEnterAssistCode = onSwitchToAssist,
            modifier = modifier.fillMaxSize(),
        )
        return
    }

    LazyColumn(
        modifier = modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        items(items = state.devices, key = { it.deviceId }) { device ->
            DeviceSummaryCard(
                device = device,
                active = device.ownsSession(state.activeSessionEndpointId),
                onClick = { onSelectDevice(device) },
            )
        }

    }
}

/**
 * 单台受控电脑列表卡片：点击整卡进入独立设备详情视图（指挥卡 + 快捷工具）。
 */
@Composable
private fun DeviceSummaryCard(
    device: DeviceCardUi,
    active: Boolean,
    onClick: () -> Unit,
) {
    val colors = NnDeskTheme.colors
    val shapes = NnDeskTheme.shapes
    val isOnline = device.reachable(active)

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .defaultMinSize(minHeight = 76.dp)
            .clip(shapes.card)
            .background(colors.surface)
            .border(
                width = 1.dp,
                color = if (active) colors.accent else colors.border,
                shape = shapes.card,
            )
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        DeviceOsBadge(os = device.os, online = isOnline, size = 40.dp)

        Spacer(modifier = Modifier.width(12.dp))

        Column(modifier = Modifier.weight(1f)) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text(
                    text = device.name,
                    style = NnDeskTheme.typography.heading,
                    color = colors.foreground,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
                if (device.favorite) {
                    Icon(
                        imageVector = Icons.Rounded.Star,
                        contentDescription = "已收藏",
                        tint = colors.warning,
                        modifier = Modifier.size(16.dp),
                    )
                }
                if (device.discoverySource == DiscoverySourceUi.ACCOUNT_SYNC) {
                    AccentTagPill(text = "同账号")
                }
            }

            Spacer(modifier = Modifier.height(3.dp))

            val baseMeta = when {
                active -> "远控会话进行中 · 点击管理或进入"
                !device.lanAddress.isNullOrBlank() -> formatDeviceAddressLabel(device.lanAddress.orEmpty())
                else -> device.shortEndpointLabel()
            }
            // 自定义 ID 放在副标题最前面，电脑名下直接能看到 ID（如「ID 666 · LAN …」）。
            val metaText = device.customAlias?.takeIf { it.isNotBlank() }
                ?.let { alias -> if (baseMeta.isBlank()) "ID $alias" else "ID $alias · $baseMeta" }
                ?: baseMeta
            Text(
                text = metaText,
                style = if (active) {
                    NnDeskTheme.typography.xs
                } else {
                    NnDeskTheme.typography.monoXs
                },
                color = if (active) colors.accent else colors.subtle,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }

        Spacer(modifier = Modifier.width(8.dp))

        StatusPill(
            reachability = if (isOnline) DeviceReachability.ONLINE else device.reachability,
            offlineDetail = formatOfflineRelative(device.lastSeenEpochSecs),
        )

        Spacer(modifier = Modifier.width(4.dp))

        Icon(
            imageVector = Icons.AutoMirrored.Rounded.KeyboardArrowRight,
            contentDescription = "进入设备详情",
            tint = colors.muted,
            modifier = Modifier.size(22.dp),
        )
    }
}

/**
 * 视觉重心自然舒展的空状态引导视图。
 */
@Composable
private fun EmptyDevicesBalancedView(
    onLoginServer: () -> Unit,
    onEnterAssistCode: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = NnDeskTheme.colors
    val shapes = NnDeskTheme.shapes

    LazyColumn(
        modifier = modifier,
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 18.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        item(key = "empty-guide-card") {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(shapes.card)
                    .background(colors.surface)
                    .border(1.dp, colors.border, shapes.card)
                    .padding(horizontal = 20.dp, vertical = 22.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Box(
                        modifier = Modifier
                            .size(44.dp)
                            .clip(shapes.panel)
                            .background(colors.accentSoft),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            imageVector = Icons.Rounded.Devices,
                            contentDescription = null,
                            tint = colors.accent,
                            modifier = Modifier.size(23.dp),
                        )
                    }
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = "添加你的第一台远程电脑",
                            style = NnDeskTheme.typography.heading,
                            color = colors.foreground,
                        )
                        Text(
                            text = "同账号免密直连 · 文件互传 · 端口映射",
                            style = NnDeskTheme.typography.xs,
                            color = colors.muted,
                            modifier = Modifier.padding(top = 2.dp),
                        )
                    }
                }

                Text(
                    text = "登录自建服务器即可自动同步名下全部受控电脑并开启免验证码直连；也可直接输入伙伴发来的 nnd1: 协助口令临时连接。",
                    style = NnDeskTheme.typography.body,
                    color = colors.muted,
                )

                PrimaryActionButton(
                    text = "登录自建服同步我的电脑",
                    onClick = onLoginServer,
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlineActionButton(
                    text = "输入协助口令远控他人",
                    onClick = onEnterAssistCode,
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        }

    }
}
