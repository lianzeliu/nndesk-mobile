// @author kongweiguang
package com.nndesk.mobile.ui.console

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import com.nndesk.mobile.theme.NnDeskTheme
import com.nndesk.mobile.ui.components.OutlineActionButton
import com.nndesk.mobile.ui.components.PrimaryActionButton

/**
 * 设备详情非同账号/无缓存凭据设备的密码/验证码输入底部抽屉。
 *
 * 设计原因：非同账号且尚无缓存凭据或活跃复用会话时，远端操作不能盲发空密码走免密握手；
 * 通过底部抽屉引导用户输入 6 位临时验证码或无人值守密码，提交后携带凭据执行目标操作。
 * 约束与取舍：
 * - 输入框采用等宽字体并支持明暗文一键显隐切换，切换热区与底部操作按钮均满足 `>= 48.dp` 触控底线；
 * - 凭据仅在当前进程内存会话级缓存（不落明文 SharedPreferences），避免持久化敏感口令风险；
 * - 全量颜色与圆角读取 `NnDeskTheme`，严禁硬编码色值。
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun DeviceCredentialSheet(
    deviceName: String,
    initialCredential: String = "",
    actionTitle: String = "连接远程桌面",
    legacyServerMode: Boolean = false,
    onDismiss: () -> Unit,
    onConfirm: (credential: String) -> Unit,
) {
    val colors = NnDeskTheme.colors
    val spacing = NnDeskTheme.spacing
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)

    var credentialDraft by rememberSaveable(deviceName) {
        mutableStateOf(initialCredential)
    }
    var showPlainText by rememberSaveable { mutableStateOf(false) }

    val trimmed = credentialDraft.trim()
    val canSubmit = trimmed.isNotEmpty()

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        shape = NnDeskTheme.shapes.bottomSheet,
        containerColor = colors.surface,
        scrimColor = colors.scrim,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .windowInsetsPadding(WindowInsets.navigationBars)
                .imePadding()
                .padding(start = 18.dp, end = 18.dp, bottom = 20.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(
                    text = "验证连接凭据",
                    style = NnDeskTheme.typography.heading,
                    color = colors.foreground,
                )
                Text(
                    text = if (legacyServerMode) {
                        "当前自建服务端版本偏旧，暂不支持同账号免密直连。请先输入「$deviceName」的 6 位临时验证码或无人值守密码以继续（升级服务端至 v0.1.1+ 后可免密）。"
                    } else {
                        "「$deviceName」非同账号免密设备，请输入 6 位临时验证码或无人值守密码以继续。"
                    },
                    style = NnDeskTheme.typography.xs,
                    color = colors.muted,
                )
            }

            OutlinedTextField(
                value = credentialDraft,
                onValueChange = { credentialDraft = it },
                singleLine = true,
                label = { Text("验证码或无人值守密码") },
                placeholder = {
                    Text(
                        text = "6 位临时验证码 或 无人值守密码",
                        style = NnDeskTheme.typography.monoSm,
                        color = colors.subtle,
                    )
                },
                textStyle = NnDeskTheme.typography.monoSm.copy(color = colors.foreground),
                visualTransformation = if (showPlainText) {
                    VisualTransformation.None
                } else {
                    PasswordVisualTransformation()
                },
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Go),
                keyboardActions = KeyboardActions(
                    onGo = { if (canSubmit) onConfirm(trimmed) },
                ),
                trailingIcon = {
                    Box(
                        modifier = Modifier
                            .defaultMinSize(
                                minWidth = spacing.minTouchTarget,
                                minHeight = spacing.minTouchTarget,
                            )
                            .clip(NnDeskTheme.shapes.ctrl)
                            .clickable(role = Role.Button) { showPlainText = !showPlainText },
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            imageVector = if (showPlainText) {
                                Icons.Rounded.VisibilityOff
                            } else {
                                Icons.Rounded.Visibility
                            },
                            contentDescription = if (showPlainText) "隐藏密码或验证码" else "显示密码或验证码",
                            tint = colors.muted,
                            modifier = Modifier.size(20.dp),
                        )
                    }
                },
                modifier = Modifier.fillMaxWidth(),
            )

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                OutlineActionButton(
                    text = "取消",
                    onClick = onDismiss,
                    modifier = Modifier.weight(1f),
                )
                PrimaryActionButton(
                    text = actionTitle,
                    enabled = canSubmit,
                    onClick = { onConfirm(trimmed) },
                    modifier = Modifier.weight(1.4f),
                )
            }
        }
    }
}
