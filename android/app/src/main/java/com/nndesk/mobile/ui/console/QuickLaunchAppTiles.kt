// @author kongweiguang
package com.nndesk.mobile.ui.console

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Apps
import androidx.compose.material.icons.rounded.Code
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.Forum
import androidx.compose.material.icons.rounded.Language
import androidx.compose.material.icons.rounded.PlayCircle
import androidx.compose.material.icons.rounded.SportsEsports
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.nndesk.mobile.bridge.RemoteAppCategoryUi
import com.nndesk.mobile.bridge.RemoteAppItemUi
import com.nndesk.mobile.theme.NnDeskTheme

/**
 * 常用应用网格单元（带「运行中」置顶绿点徽标）与自定义启动路径添加弹窗（`QuickLaunchAppTiles.kt`）。
 *
 * 设计原因：从 [QuickLaunchAppsSection] 拆分图标网格单元与弹窗，使两个文件均保持在 260 行左右，
 * 并为 `app.isRunning == true` 的应用叠加高对比「运行中」主题徽标（100% 读取 `NnDeskTheme.colors`）。
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun QuickLaunchAppTile(
    app: RemoteAppItemUi,
    dimmed: Boolean,
    onClick: () -> Unit,
    onLongClick: (() -> Unit)?,
    modifier: Modifier = Modifier,
) {
    val colors = NnDeskTheme.colors
    val (tileBg, iconFg) = colors.remoteAppIconColors(app.category)
    val effectiveAlpha = if (dimmed) 0.55f else 1f
    val shape = NnDeskTheme.shapes.ctrl
    Row(modifier.defaultMinSize(minHeight = 52.dp).clip(shape).background(colors.surface)
        .border(1.dp, colors.border, shape).combinedClickable(role = Role.Button, onClick = onClick, onLongClick = onLongClick)
        .padding(horizontal = 9.dp, vertical = 5.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Box {
            Icon(resolveCategoryVector(app.category), null,
                Modifier.size(32.dp).background(tileBg.copy(alpha = effectiveAlpha), shape).padding(7.dp), tint = iconFg)
            if (app.isRunning && !dimmed) Box(Modifier.align(Alignment.TopEnd).size(8.dp)
                .background(colors.successDot, NnDeskTheme.shapes.pill).border(1.dp, colors.surface, NnDeskTheme.shapes.pill))
        }
        Text(app.name, style = NnDeskTheme.typography.sm, color = colors.foreground.copy(alpha = effectiveAlpha),
            maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
}

/** 与已添加应用共用行高，离线时仍可编辑本地启动路径。 */
@Composable
internal fun AddCustomAppTile(onClick: () -> Unit, modifier: Modifier = Modifier) {
    val colors = NnDeskTheme.colors
    val shape = NnDeskTheme.shapes.ctrl
    Row(modifier.defaultMinSize(minHeight = 52.dp).clip(shape).border(1.dp, colors.border, shape)
        .clickable(role = Role.Button, onClick = onClick).padding(horizontal = 9.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Icon(
            imageVector = Icons.Rounded.Add,
            contentDescription = null,
            modifier = Modifier.size(32.dp).background(colors.surfaceSubtle, shape).padding(7.dp),
            tint = colors.muted,
        )
        Text("添加应用", style = NnDeskTheme.typography.sm, color = colors.muted)
    }
}

/** 仅在名称与路径完整时保存，允许离线预先配置常用应用。 */
@Composable
internal fun AddCustomRemoteAppDialog(
    onConfirm: (name: String, path: String, args: List<String>) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = NnDeskTheme.colors
    var appName by rememberSaveable { mutableStateOf("") }
    var exePath by rememberSaveable { mutableStateOf("") }
    var rawArgs by rememberSaveable { mutableStateOf("") }

    val canSubmit = appName.isNotBlank() && exePath.isNotBlank()

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.surface,
        shape = NnDeskTheme.shapes.card,
        title = {
            Text("添加常用应用", style = NnDeskTheme.typography.heading, color = colors.foreground)
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(
                    text = "输入远端电脑上的程序名称与可执行路径，保存到常用应用后即可启动程序并连接桌面。",
                    style = NnDeskTheme.typography.xs,
                    color = colors.muted,
                )
                OutlinedTextField(
                    value = appName,
                    onValueChange = { appName = it },
                    singleLine = true,
                    label = { Text("应用显示名称") },
                    placeholder = { Text("例如：VS Code / Steam") },
                    textStyle = NnDeskTheme.typography.body.copy(color = colors.foreground),
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = exePath,
                    onValueChange = { exePath = it },
                    singleLine = true,
                    label = { Text("远端可执行文件路径") },
                    placeholder = { Text("C:\\Windows\\notepad.exe") },
                    textStyle = NnDeskTheme.typography.monoSm.copy(color = colors.foreground),
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = rawArgs,
                    onValueChange = { rawArgs = it },
                    singleLine = true,
                    label = { Text("启动参数（可选，空格分隔）") },
                    placeholder = { Text("留空则默认无参启动") },
                    textStyle = NnDeskTheme.typography.monoSm.copy(color = colors.foreground),
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        },
        confirmButton = {
            TextButton(
                enabled = canSubmit,
                onClick = {
                    val parsedArgs = rawArgs.trim().split(Regex("\\s+")).filter { it.isNotEmpty() }
                    onConfirm(appName.trim(), exePath.trim(), parsedArgs)
                },
            ) {
                Text(
                    text = "添加",
                    style = NnDeskTheme.typography.bodyMedium,
                    color = if (canSubmit) colors.accent else colors.subtle,
                )
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text("取消", style = NnDeskTheme.typography.bodyMedium, color = colors.muted)
            }
        },
    )
}

private fun resolveCategoryVector(category: RemoteAppCategoryUi): ImageVector =
    when (category) {
        RemoteAppCategoryUi.BROWSER -> Icons.Rounded.Language
        RemoteAppCategoryUi.TERMINAL -> Icons.Rounded.Code
        RemoteAppCategoryUi.CODE_IDE -> Icons.Rounded.Code
        RemoteAppCategoryUi.GAME -> Icons.Rounded.SportsEsports
        RemoteAppCategoryUi.FILE_EXPLORER -> Icons.Rounded.Folder
        RemoteAppCategoryUi.OFFICE_DOC -> Icons.Rounded.Description
        RemoteAppCategoryUi.MEDIA_CREATIVE -> Icons.Rounded.PlayCircle
        RemoteAppCategoryUi.CHAT_SOCIAL -> Icons.Rounded.Forum
        RemoteAppCategoryUi.SYSTEM_TOOL -> Icons.Rounded.Tune
        RemoteAppCategoryUi.GENERIC_APP -> Icons.Rounded.Apps
    }
