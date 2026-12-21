// @author kongweiguang
package com.nndesk.mobile.ui.console

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import com.nndesk.mobile.theme.NnDeskTheme

/**
 * 离线设备点击受限操作时显示的非破坏提示行。
 */
@Composable
internal fun OfflineActionHintRow(hint: String, onDismiss: () -> Unit) {
    val colors = NnDeskTheme.colors
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(NnDeskTheme.shapes.ctrl)
            .background(colors.surface)
            .border(1.dp, colors.border, NnDeskTheme.shapes.ctrl)
            .clickable(onClick = onDismiss)
            .padding(horizontal = 14.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(
            text = hint,
            style = NnDeskTheme.typography.sm,
            color = colors.muted,
            modifier = Modifier.weight(1f),
        )
        Text(
            text = "知道了",
            style = NnDeskTheme.typography.xs,
            color = colors.accent,
        )
    }
}


/**
 * 格式化离线最后可见相对时间。
 */
internal fun formatOfflineRelative(lastSeenEpochSecs: Long?): String? {
    val seen = lastSeenEpochSecs ?: return null
    val nowSecs = System.currentTimeMillis() / 1000L
    val delta = (nowSecs - seen).coerceAtLeast(0L)
    return when {
        delta < 60L -> "刚刚"
        delta < 3600L -> "${delta / 60L}m前"
        delta < 86_400L -> "${delta / 3600L}h前"
        else -> "${delta / 86_400L}d前"
    }
}
