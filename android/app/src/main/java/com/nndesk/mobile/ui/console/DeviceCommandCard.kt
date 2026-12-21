// @author kongweiguang
package com.nndesk.mobile.ui.console

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.nndesk.mobile.bridge.*
import com.nndesk.mobile.theme.NnDeskTheme
import com.nndesk.mobile.ui.components.DeviceOsBadge
import com.nndesk.mobile.ui.components.StatusPill

/** 活跃会话比发现状态优先，短暂掉线时仍能返回或断开本机连接。 */
@Composable
internal fun DeviceCommandCard(
    device: DeviceCardUi,
    online: Boolean,
    active: Boolean,
    phase: SessionLifecyclePhase?,
    onPrimary: () -> Unit,
    onSecondary: () -> Unit,
) {
    val colors = NnDeskTheme.colors
    val shape = NnDeskTheme.shapes.card
    val offlineTime = formatOfflineRelative(device.lastSeenEpochSecs)
    val metadata = buildList {
        when (device.os) {
            DeviceOsKind.WINDOWS -> add("Windows")
            DeviceOsKind.MACOS -> add("macOS")
            DeviceOsKind.LINUX -> add("Linux")
            DeviceOsKind.UNKNOWN -> Unit
        }
        device.customAlias?.takeIf { it.isNotBlank() }?.let { add("ID $it") }
        when {
            !online -> add(listOfNotNull("离线", offlineTime).joinToString(" "))
            device.discoverySource == DiscoverySourceUi.ACCOUNT_SYNC -> add("账号同步")
        }
        val identity = device.lanAddress?.takeIf { online } ?: device.shortEndpointLabel()
        if (identity.isNotBlank()) add(identity)
        if (device.canWakeOnLan) add("已配 WoL")
    }
    Column(
        modifier = Modifier.fillMaxWidth().clip(shape).background(colors.surface)
            .border(1.dp, if (active) colors.accent.copy(alpha = 0.42f) else colors.border, shape),
    ) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                DeviceOsBadge(os = device.os, online = online, size = 44.dp)
                Column(
                    modifier = Modifier.weight(1f),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Text(
                            text = device.name,
                            modifier = Modifier.weight(1f, fill = false),
                            style = NnDeskTheme.typography.heading,
                            color = colors.foreground,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        StatusPill(reachability = if (online) DeviceReachability.ONLINE else device.reachability, offlineDetail = offlineTime)
                    }
                    if (metadata.isNotEmpty()) {
                        Text(
                            text = metadata.joinToString(" · "),
                            style = NnDeskTheme.typography.xs,
                            color = colors.muted,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                CommandAction(
                    text = when {
                        active -> "返回远控画面"
                        online -> "连接桌面"
                        device.canWakeOnLan -> "局域网唤醒"
                        else -> "设备离线"
                    },
                    icon = if (online || active) Icons.Outlined.DesktopWindows else Icons.Outlined.PowerSettingsNew,
                    modifier = Modifier.weight(1f),
                    action = onPrimary,
                    primary = true,
                    enabled = active || online || device.canWakeOnLan,
                )
                CommandAction(
                    text = when {
                        active -> "断开连接"
                        online -> "横屏连接"
                        device.canWakeOnLan -> "配置 WoL"
                        else -> "配置远程开机"
                    },
                    icon = when {
                        active -> Icons.Outlined.Close
                        online -> Icons.Outlined.StayCurrentLandscape
                        else -> Icons.Outlined.Settings
                    },
                    modifier = Modifier.weight(1f),
                    action = onSecondary,
                    primary = online && !active,
                    danger = active,
                )
            }
        }
        if (active) {
            val status = when (phase) {
                SessionLifecyclePhase.RECONNECTING -> "正在重新连接"
                SessionLifecyclePhase.STREAMING -> "本机远控会话进行中"
                SessionLifecyclePhase.DISCONNECTING -> "正在断开连接"
                SessionLifecyclePhase.FAILED, SessionLifecyclePhase.CLOSED -> "连接已结束"
                else -> "正在连接远端桌面"
            }
            androidx.compose.material3.HorizontalDivider(thickness = 1.dp, color = colors.border)
            Row(
                modifier = Modifier.fillMaxWidth().background(colors.accentSoft).padding(horizontal = 14.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Icon(Icons.Outlined.DesktopWindows, null, Modifier.size(16.dp), tint = colors.accent)
                Text(status, Modifier.weight(1f), style = NnDeskTheme.typography.xs, color = colors.foreground)
                Text("端到端加密", style = NnDeskTheme.typography.xs, color = colors.muted)
            }
        }
    }
}

/** 中性次按钮保留主操作的视觉优先级，断开连接使用轻量危险底色与描边。 */
@Composable
private fun CommandAction(
    text: String,
    icon: ImageVector,
    modifier: Modifier,
    action: () -> Unit,
    primary: Boolean = false,
    enabled: Boolean = true,
    danger: Boolean = false,
) {
    val colors = NnDeskTheme.colors
    val shape = NnDeskTheme.shapes.ctrl
    val tint = when {
        !enabled -> colors.subtle
        primary -> colors.primaryForeground
        danger -> colors.danger
        else -> colors.foreground
    }
    val fill = when {
        !enabled -> colors.hover
        primary -> colors.accent
        danger -> colors.dangerSoft
        else -> colors.surface
    }
    val border = when {
        primary -> fill
        danger -> colors.danger.copy(alpha = 0.35f)
        else -> colors.borderStrong
    }
    Row(
        modifier = modifier
            .clip(shape)
            .background(fill)
            .border(1.dp, border, shape)
            .clickable(enabled = enabled, role = Role.Button, onClick = action)
            .heightIn(min = 48.dp)
            .padding(4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp, Alignment.CenterHorizontally),
    ) {
        Icon(imageVector = icon, contentDescription = null, modifier = Modifier.size(17.dp), tint = tint)
        Text(text = text, style = NnDeskTheme.typography.sm, color = tint, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** 两列保留独立入口，短副标题在最窄手机上仍有空间。 */
@Composable
internal fun DeviceToolCards(
    online: Boolean,
    onWatch: () -> Unit,
    onFiles: () -> Unit,
    onPower: () -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("快捷工具", style = NnDeskTheme.typography.heading, color = NnDeskTheme.colors.foreground)
        Row(modifier = Modifier.height(IntrinsicSize.Max), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            ToolCard(
                title = "观看模式", subtitle = "只看不控", icon = Icons.Outlined.Visibility,
                modifier = Modifier.weight(1f), dimmed = !online, action = onWatch,
            )
            ToolCard(
                title = "文件传输", subtitle = "文件管理", icon = Icons.Outlined.FolderOpen,
                modifier = Modifier.weight(1f), dimmed = !online, action = onFiles,
            )
        }
        ToolCard(
            title = "电源与运维", subtitle = "锁屏与唤醒", icon = Icons.Outlined.PowerSettingsNew,
            modifier = Modifier.fillMaxWidth(), dimmed = false, action = onPower,
        )
    }
}

/** 只弱化依赖远端的工具，保留点击热区以说明离线原因。 */
@Composable
private fun ToolCard(
    title: String,
    subtitle: String,
    icon: ImageVector,
    modifier: Modifier,
    dimmed: Boolean,
    action: () -> Unit,
) {
    val colors = NnDeskTheme.colors
    val shape = NnDeskTheme.shapes.card
    Row(
        modifier = modifier
            .clip(shape)
            .background(colors.surface)
            .border(1.dp, colors.border, shape)
            .clickable(role = Role.Button, onClick = action)
            .fillMaxHeight()
            .heightIn(min = 68.dp)
            .padding(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(
            imageVector = icon,
            contentDescription = null,
            modifier = Modifier
                .size(36.dp)
                .background(if (dimmed) colors.surfaceSubtle else colors.accentSoft, NnDeskTheme.shapes.ctrl)
                .padding(9.dp),
            tint = if (dimmed) colors.subtle else colors.accent,
        )
        Spacer(modifier = Modifier.width(10.dp))
        Column(modifier = Modifier.weight(1f)) {
            Text(text = title, style = NnDeskTheme.typography.bodyMedium, color = if (dimmed) colors.muted else colors.foreground)
            Text(
                text = subtitle,
                style = NnDeskTheme.typography.xs,
                color = if (dimmed) colors.subtle else colors.muted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Icon(
            imageVector = Icons.Outlined.ChevronRight,
            contentDescription = null,
            modifier = Modifier.size(16.dp),
            tint = colors.subtle,
        )
    }
}
