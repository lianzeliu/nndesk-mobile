// @author kongweiguang
package com.nndesk.mobile.ui.console

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Star
import androidx.compose.material.icons.rounded.StarBorder
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.nndesk.mobile.bridge.RecentPeerUi
import com.nndesk.mobile.theme.NnDeskTheme

/**
 * 存在后台保持远控会话时紧贴顶栏下方的返回/断开横幅（在三栏主控台与独立设备详情页共享复用）。
 */
@Composable
internal fun ActiveSessionReturnStrip(
    peerName: String,
    onReturnSession: () -> Unit,
    onDisconnect: () -> Unit,
) {
    val colors = NnDeskTheme.colors
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(colors.accentSoft)
            .clickable(role = Role.Button, onClick = onReturnSession)
            .padding(start = 16.dp, end = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(
            text = "正在远控 $peerName · 点击返回画面",
            style = NnDeskTheme.typography.smMedium,
            color = colors.accent,
            modifier = Modifier
                .weight(1f)
                .padding(vertical = 10.dp),
        )
        Box(
            modifier = Modifier
                .defaultMinSize(
                    minWidth = NnDeskTheme.spacing.minTouchTarget,
                    minHeight = NnDeskTheme.spacing.minTouchTarget,
                )
                .clickable(role = Role.Button, onClick = onDisconnect),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                text = "断开",
                style = NnDeskTheme.typography.smMedium,
                color = colors.danger,
            )
        }
    }
    HorizontalDivider(thickness = 1.dp, color = colors.border)
}

/**
 * 远程协助页最近连接胶囊：点击一键回填，左右附带 `48dp` 星标与单条移除热区。
 */
@Composable
internal fun RecentPeerCapsule(
    peer: RecentPeerUi,
    onFill: () -> Unit,
    onToggleStar: () -> Unit,
    onRemove: () -> Unit,
) {
    val colors = NnDeskTheme.colors
    val spacing = NnDeskTheme.spacing
    Row(
        modifier = Modifier
            .defaultMinSize(minHeight = spacing.minTouchTarget)
            .clip(NnDeskTheme.shapes.pill)
            .background(colors.surfaceSubtle)
            .border(1.dp, colors.border, NnDeskTheme.shapes.pill)
            .clickable(role = Role.Button, onClick = onFill)
            .padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier = Modifier
                .size(spacing.minTouchTarget)
                .clickable(role = Role.Button, onClick = onToggleStar),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = if (peer.favorite) Icons.Rounded.Star else Icons.Rounded.StarBorder,
                contentDescription = "星标",
                tint = if (peer.favorite) colors.warning else colors.muted,
                modifier = Modifier.size(17.dp),
            )
        }
        Text(
            text = peer.displayName,
            style = NnDeskTheme.typography.smMedium,
            color = colors.foreground,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(horizontal = 4.dp),
        )
        Box(
            modifier = Modifier
                .size(spacing.minTouchTarget)
                .clickable(role = Role.Button, onClick = onRemove),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = Icons.Rounded.Close,
                contentDescription = "移除记录",
                tint = colors.subtle,
                modifier = Modifier.size(16.dp),
            )
        }
    }
}

/**
 * 设置页分段单选切换条。
 */
@Composable
internal fun <T> SegmentedOptionRow(
    options: List<Pair<T, String>>,
    selected: T,
    onSelect: (T) -> Unit,
) {
    val colors = NnDeskTheme.colors
    val shapes = NnDeskTheme.shapes
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(shapes.ctrl)
            .background(colors.surfaceSubtle)
            .border(1.dp, colors.border, shapes.ctrl)
            .padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(3.dp),
    ) {
        options.forEach { (value, label) ->
            val isSelected = value == selected
            Box(
                modifier = Modifier
                    .weight(1f)
                    .defaultMinSize(minHeight = NnDeskTheme.spacing.minTouchTarget)
                    .clip(shapes.sm)
                    .background(if (isSelected) colors.selected else colors.surfaceSubtle)
                    .clickable(role = Role.RadioButton) { onSelect(value) }
                    .padding(horizontal = 6.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    text = label,
                    style = NnDeskTheme.typography.smMedium,
                    color = if (isSelected) colors.accent else colors.muted,
                    textAlign = TextAlign.Center,
                    maxLines = 1,
                    softWrap = false,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

/**
 * 设置页整行可点击开关组件（满足 `>=48dp` 触控热区）。
 */
@Composable
internal fun SettingSwitchRow(
    title: String,
    subtitle: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
) {
    val colors = NnDeskTheme.colors
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .defaultMinSize(minHeight = NnDeskTheme.spacing.minTouchTarget)
            .clip(NnDeskTheme.shapes.ctrl)
            .clickable(role = Role.Switch) { onCheckedChange(!checked) }
            .padding(vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Column(modifier = Modifier.weight(1f).padding(end = 12.dp)) {
            Text(text = title, style = NnDeskTheme.typography.bodyMedium, color = colors.foreground)
            Text(
                text = subtitle,
                style = NnDeskTheme.typography.xs,
                color = colors.muted,
                modifier = Modifier.padding(top = 2.dp),
            )
        }
        Switch(
            checked = checked,
            onCheckedChange = onCheckedChange,
            colors = SwitchDefaults.colors(
                checkedThumbColor = colors.primaryForeground,
                checkedTrackColor = colors.accent,
                uncheckedThumbColor = colors.muted,
                uncheckedTrackColor = colors.hover,
                uncheckedBorderColor = colors.borderStrong,
            ),
        )
    }
}
