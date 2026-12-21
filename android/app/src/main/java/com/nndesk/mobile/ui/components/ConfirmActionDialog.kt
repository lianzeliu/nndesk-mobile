// @author kongweiguang
package com.nndesk.mobile.ui.components

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.nndesk.mobile.theme.NnDeskTheme

/**
 * 危险或不可逆操作（删除设备、退出登录吊销、远程重启/关机、取消大文件传输）的统一二次确认弹窗。
 */
@Composable
fun ConfirmActionDialog(
    title: String,
    message: String,
    confirmLabel: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
    isDanger: Boolean = true,
) {
    val colors = NnDeskTheme.colors
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.surface,
        titleContentColor = colors.foreground,
        textContentColor = colors.muted,
        shape = NnDeskTheme.shapes.card,
        title = {
            Text(text = title, style = NnDeskTheme.typography.heading)
        },
        text = {
            Text(text = message, style = NnDeskTheme.typography.body)
        },
        confirmButton = {
            TextButton(onClick = onConfirm) {
                Text(
                    text = confirmLabel,
                    style = NnDeskTheme.typography.bodyMedium,
                    color = if (isDanger) colors.danger else colors.accent,
                )
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(
                    text = "取消",
                    style = NnDeskTheme.typography.bodyMedium,
                    color = colors.muted,
                )
            }
        },
    )
}

/**
 * 单行文本输入弹窗（用于设备重命名、新建远端文件夹）。
 */
@Composable
fun SingleInputDialog(
    title: String,
    initialValue: String,
    placeholder: String,
    confirmLabel: String = "保存",
    supportingHint: String? = null,
    onConfirm: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = NnDeskTheme.colors
    var draft by rememberSaveable(initialValue) { mutableStateOf(initialValue) }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = colors.surface,
        shape = NnDeskTheme.shapes.card,
        title = {
            Text(
                text = title,
                style = NnDeskTheme.typography.heading,
                color = colors.foreground,
            )
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (!supportingHint.isNullOrBlank()) {
                    Text(
                        text = supportingHint,
                        style = NnDeskTheme.typography.xs,
                        color = colors.muted,
                    )
                }
                OutlinedTextField(
                    value = draft,
                    onValueChange = { draft = it },
                    singleLine = true,
                    placeholder = {
                        Text(
                            text = placeholder,
                            style = NnDeskTheme.typography.body,
                            color = colors.subtle,
                        )
                    },
                    textStyle = NnDeskTheme.typography.body.copy(color = colors.foreground),
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        },
        confirmButton = {
            TextButton(
                enabled = draft.trim().isNotEmpty(),
                onClick = { onConfirm(draft.trim()) },
            ) {
                Text(
                    text = confirmLabel,
                    style = NnDeskTheme.typography.bodyMedium,
                    color = if (draft.trim().isNotEmpty()) colors.accent else colors.subtle,
                )
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(
                    text = "取消",
                    style = NnDeskTheme.typography.bodyMedium,
                    color = colors.muted,
                )
            }
        },
    )
}
