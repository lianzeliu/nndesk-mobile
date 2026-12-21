// @author kongweiguang
package com.nndesk.mobile.ui.console

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.ContentPaste
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.nndesk.mobile.bridge.ConsoleBridge
import com.nndesk.mobile.bridge.ConsoleUiState
import com.nndesk.mobile.theme.NnDeskTheme
import com.nndesk.mobile.ui.components.AccentTagPill
import com.nndesk.mobile.ui.components.ConfirmActionDialog
import com.nndesk.mobile.ui.components.PrimaryActionButton

/**
 * Tab 2「远程协助」页：单框智能拆填 `nnd1:` 票据与 6 位 PIN与最近连接胶囊。
 * 严格遵循纯主控端设计，不放置任何虚假“允许控制本手机”卡片。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun RemoteAssistTabScreen(
    state: ConsoleUiState,
    bridge: ConsoleBridge,
    onConnectTarget: (targetTicketOrEndpoint: String, pin: String, hintName: String?) -> Unit,
    modifier: Modifier = Modifier,
    targetText: String = "",
    onTargetTextChange: (String) -> Unit = {},
    pinText: String = "",
    onPinTextChange: (String) -> Unit = {},
    parsedHintName: String? = null,
    onParsedHintNameChange: (String?) -> Unit = {},
) {
    val colors = NnDeskTheme.colors
    val shapes = NnDeskTheme.shapes
    val spacing = NnDeskTheme.spacing

    var pinVisible by rememberSaveable { mutableStateOf(true) }
    var parseFeedback by remember { mutableStateOf<String?>(null) }
    var autoCheckedOnce by rememberSaveable { mutableStateOf(false) }
    var confirmClearRecents by remember { mutableStateOf(false) }

    fun applySmartParse(raw: String, fromClipboardButton: Boolean): Boolean {
        val parsed = bridge.parseAssistInput(raw)
        if (parsed.validTarget) {
            onTargetTextChange(parsed.targetTicketOrEndpoint)
            if (parsed.pin.isNotEmpty()) {
                onPinTextChange(parsed.pin)
                parseFeedback = "已自动识别连接票据与 6 位验证码"
            } else if (fromClipboardButton) {
                parseFeedback = "已识别连接目标，请补充验证码或直接发起连接"
            }
            onParsedHintNameChange(parsed.deviceHint)
            return true
        }
        return false
    }

    Column(
        modifier = modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        // 1. 焦点口令智能连接卡
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(shapes.card)
                .background(colors.surface)
                .border(1.dp, colors.border, shapes.card)
                .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(
                    text = "远控伙伴电脑",
                    style = NnDeskTheme.typography.heading,
                    color = colors.foreground,
                )
                Row(
                    modifier = Modifier
                        .defaultMinSize(minHeight = spacing.minTouchTarget)
                        .clip(shapes.pill)
                        .clickable(role = Role.Button) {
                            val clip = bridge.readClipboardAssistCandidate()
                            if (clip != null && (clip.validTarget || clip.pin.isNotEmpty())) {
                                if (clip.targetTicketOrEndpoint.isNotEmpty()) {
                                    onTargetTextChange(clip.targetTicketOrEndpoint)
                                }
                                if (clip.pin.isNotEmpty()) {
                                    onPinTextChange(clip.pin)
                                }
                                onParsedHintNameChange(clip.deviceHint)
                                parseFeedback = "已从剪贴板拆填连接口令"
                            } else {
                                parseFeedback = "剪贴板中未检测到有效的 nnd1: 票据或节点标识"
                            }
                        }
                        .padding(horizontal = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(5.dp),
                ) {
                    Icon(
                        imageVector = Icons.Rounded.ContentPaste,
                        contentDescription = null,
                        tint = colors.accent,
                        modifier = Modifier.size(16.dp),
                    )
                    Text(
                        text = "粘贴识别口令",
                        style = NnDeskTheme.typography.smMedium,
                        color = colors.accent,
                    )
                }
            }

            OutlinedTextField(
                value = targetText,
                onValueChange = { next ->
                    val looksComposite = state.preferences.autoReadClipboardTicket &&
                        (next.contains('\n') || next.contains(' ') || next.contains("nnd1:")) &&
                        next.length - targetText.length >= 6
                    if (looksComposite && applySmartParse(next, fromClipboardButton = false)) {
                        return@OutlinedTextField
                    }
                    onTargetTextChange(next)
                    parseFeedback = null
                },
                singleLine = true,
                label = {
                    Text(
                        text = "连接凭证（nnd1:票据 / 完整口令）",
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                },
                placeholder = {
                    Text(
                        text = "粘贴完整分享口令自动拆填",
                        style = NnDeskTheme.typography.body,
                        color = colors.subtle,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                },
                textStyle = NnDeskTheme.typography.monoSm.copy(color = colors.foreground),
                trailingIcon = {
                    if (targetText.isNotEmpty()) {
                        Box(
                            modifier = Modifier
                                .defaultMinSize(
                                    minWidth = spacing.minTouchTarget,
                                    minHeight = spacing.minTouchTarget,
                                )
                                .clickable(role = Role.Button) {
                                    onTargetTextChange("")
                                    onParsedHintNameChange(null)
                                    parseFeedback = null
                                },
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(
                                imageVector = Icons.Rounded.Close,
                                contentDescription = "清空凭证",
                                tint = colors.muted,
                                modifier = Modifier.size(18.dp),
                            )
                        }
                    }
                },
                modifier = Modifier
                    .fillMaxWidth()
                    .onFocusChanged { focusState ->
                        if (
                            focusState.isFocused &&
                            !autoCheckedOnce &&
                            targetText.isEmpty() &&
                            state.preferences.autoReadClipboardTicket
                        ) {
                            autoCheckedOnce = true
                            val candidate = bridge.readClipboardAssistCandidate()
                            if (candidate != null && candidate.validTarget) {
                                onTargetTextChange(candidate.targetTicketOrEndpoint)
                                if (candidate.pin.isNotEmpty()) onPinTextChange(candidate.pin)
                                onParsedHintNameChange(candidate.deviceHint)
                                parseFeedback = "已识别剪贴板口令并自动填入"
                            }
                        }
                    },
            )

            OutlinedTextField(
                value = pinText,
                onValueChange = onPinTextChange,
                singleLine = true,
                label = {
                    Text(
                        text = "6 位临时验证码 或 无人值守密码",
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                },
                placeholder = {
                    Text(
                        text = "同账号信任电脑可留空免输",
                        style = NnDeskTheme.typography.body,
                        color = colors.subtle,
                    )
                },
                visualTransformation = if (pinVisible) {
                    VisualTransformation.None
                } else {
                    PasswordVisualTransformation()
                },
                textStyle = NnDeskTheme.typography.monoBody.copy(color = colors.foreground),
                trailingIcon = {
                    Box(
                        modifier = Modifier
                            .defaultMinSize(
                                minWidth = spacing.minTouchTarget,
                                minHeight = spacing.minTouchTarget,
                            )
                            .clickable(role = Role.Button) { pinVisible = !pinVisible },
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            imageVector = if (pinVisible) Icons.Rounded.VisibilityOff else Icons.Rounded.Visibility,
                            contentDescription = if (pinVisible) "隐藏密码" else "显示密码",
                            tint = colors.muted,
                            modifier = Modifier.size(19.dp),
                        )
                    }
                },
                modifier = Modifier.fillMaxWidth(),
            )

            if (!parseFeedback.isNullOrBlank()) {
                Text(
                    text = parseFeedback.orEmpty(),
                    style = NnDeskTheme.typography.xs,
                    color = colors.accent,
                )
            }

            PrimaryActionButton(
                text = "发起连接 →",
                enabled = targetText.isNotBlank(),
                onClick = {
                    onConnectTarget(targetText.trim(), pinText.trim(), parsedHintName)
                },
                modifier = Modifier.fillMaxWidth(),
            )
        }

        // 2. 最近连接快捷胶囊区
        if (state.recentPeers.isNotEmpty()) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(shapes.card)
                    .background(colors.surface)
                    .border(1.dp, colors.border, shapes.card)
                    .padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text(
                        text = "最近连接",
                        style = NnDeskTheme.typography.heading,
                        color = colors.foreground,
                    )
                    Box(
                        modifier = Modifier
                            .defaultMinSize(minHeight = spacing.minTouchTarget)
                            .clickable(role = Role.Button) { confirmClearRecents = true }
                            .padding(horizontal = 8.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            text = "清空",
                            style = NnDeskTheme.typography.sm,
                            color = colors.muted,
                        )
                    }
                }

                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    state.recentPeers.forEach { peer ->
                        RecentPeerCapsule(
                            peer = peer,
                            onFill = {
                                onTargetTextChange(peer.ticketOrId)
                                onParsedHintNameChange(peer.displayName)
                            },
                            onToggleStar = { bridge.toggleRecentPeerFavorite(peer.endpointId) },
                            onRemove = { bridge.removeRecentPeer(peer.endpointId) },
                        )
                    }
                }
            }
        }

    }

    if (confirmClearRecents) {
        ConfirmActionDialog(
            title = "清空最近连接",
            message = "确定清除全部最近连接快捷记录吗？已保存在「设备」页的电脑不受影响。",
            confirmLabel = "清空",
            onConfirm = {
                bridge.clearRecentPeers()
                confirmClearRecents = false
            },
            onDismiss = { confirmClearRecents = false },
        )
    }
}
