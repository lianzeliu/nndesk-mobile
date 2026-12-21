// @author kongweiguang
package com.nndesk.mobile.ui.console

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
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
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.nndesk.mobile.BuildConfig
import com.nndesk.mobile.bridge.ConsoleBridge
import com.nndesk.mobile.bridge.ConsoleUiState
import com.nndesk.mobile.bridge.SessionInteractionMode
import com.nndesk.mobile.bridge.shortenEndpointId
import com.nndesk.mobile.theme.NnDeskTheme
import com.nndesk.mobile.theme.NnDeskThemeMode
import com.nndesk.mobile.ui.components.ConfirmActionDialog
import com.nndesk.mobile.ui.components.OutlineActionButton
import com.nndesk.mobile.ui.components.PrimaryActionButton

/**
 * Tab 3「我的」与设置页：自建 `nndesk-server` 账号同步/吊销退出与远控操控默认偏好。
 */
@Composable
fun ProfileSettingsTabScreen(
    state: ConsoleUiState,
    bridge: ConsoleBridge,
    modifier: Modifier = Modifier,
) {
    val colors = NnDeskTheme.colors
    val shapes = NnDeskTheme.shapes
    val prefs = state.preferences
    val account = state.account

    var serverUrlDraft by rememberSaveable(account.serverUrl, prefs.serverUrl) {
        mutableStateOf(account.serverUrl.ifEmpty { prefs.serverUrl })
    }
    var usernameDraft by rememberSaveable { mutableStateOf("") }
    var passwordDraft by rememberSaveable { mutableStateOf("") }
    var registerMode by rememberSaveable { mutableStateOf(false) }
    var confirmLogout by remember { mutableStateOf(false) }
    var accessKeyDraft by rememberSaveable(prefs.accessKey) {
        mutableStateOf(prefs.accessKey)
    }
    // 登录/注册/探测/同步前先把密钥草稿落盘生效，避免只输未保存时请求不带 X-Access-Key。
    val commitAccessKey = {
        val desired = accessKeyDraft.trim()
        if (desired != prefs.accessKey) {
            bridge.updatePreferences { it.copy(accessKey = desired) }
        }
    }

    Column(
        modifier = modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        // 1. 自建服务器与账号同步卡
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(shapes.card)
                .background(colors.surface)
                .border(1.dp, colors.border, shapes.card)
                .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                text = "自建服务器与账号同步",
                style = NnDeskTheme.typography.heading,
                color = colors.foreground,
            )

            if (account.loggedIn) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(shapes.ctrl)
                        .background(colors.surfaceSubtle)
                        .border(1.dp, colors.border, shapes.ctrl)
                        .padding(12.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Text(
                        text = account.username,
                        style = NnDeskTheme.typography.heading,
                        color = colors.foreground,
                    )
                    Text(
                        text = account.serverUrl,
                        style = NnDeskTheme.typography.monoXs,
                        color = colors.muted,
                    )
                    Text(
                        text = account.displaySyncStatusLine,
                        style = NnDeskTheme.typography.xs,
                        color = if (account.isLegacyServerMode) colors.warning else colors.success,
                    )
                    if (account.isLegacyServerMode) {
                        Text(
                            text = "服务端版本偏旧，暂不支持同账号免密直连；升级 nndesk-server 至 v0.1.1+ 后点击「立即同步」即可开启。",
                            style = NnDeskTheme.typography.micro,
                            color = colors.muted,
                        )
                    }
                }


                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    OutlinedTextField(
                        value = accessKeyDraft,
                        onValueChange = { accessKeyDraft = it },
                        singleLine = true,
                        label = { Text("访问密钥") },
                        visualTransformation = PasswordVisualTransformation(),
                        textStyle = NnDeskTheme.typography.monoSm.copy(color = colors.foreground),
                        modifier = Modifier.weight(1f),
                    )
                    OutlineActionButton(
                        text = "保存密钥",
                        onClick = { commitAccessKey() },
                    )
                }

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    OutlineActionButton(
                        text = if (account.syncing) "同步中…" else "立即同步",
                        enabled = !account.syncing,
                        onClick = { commitAccessKey(); bridge.syncAccountDevices() },
                        modifier = Modifier.weight(1f),
                    )
                    OutlineActionButton(
                        text = "退出登录",
                        isDanger = true,
                        onClick = { confirmLogout = true },
                        modifier = Modifier.weight(1f),
                    )
                }
            } else {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    OutlinedTextField(
                        value = serverUrlDraft,
                        onValueChange = { serverUrlDraft = it },
                        singleLine = true,
                        label = { Text("自建服务器地址") },
                        placeholder = { Text("http://192.168.1.10:8080") },
                        textStyle = NnDeskTheme.typography.monoSm.copy(color = colors.foreground),
                        modifier = Modifier.weight(1f),
                    )
                    OutlineActionButton(
                        text = if (account.probing) "探测中" else "测试连通",
                        enabled = !account.probing && serverUrlDraft.isNotBlank(),
                        onClick = { commitAccessKey(); bridge.probeServer(serverUrlDraft) },
                    )
                }


                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    OutlinedTextField(
                        value = accessKeyDraft,
                        onValueChange = { accessKeyDraft = it },
                        singleLine = true,
                        label = { Text("访问密钥") },
                        visualTransformation = PasswordVisualTransformation(),
                        textStyle = NnDeskTheme.typography.monoSm.copy(color = colors.foreground),
                        modifier = Modifier.weight(1f),
                    )
                    OutlineActionButton(
                        text = "保存密钥",
                        onClick = { commitAccessKey() },
                    )
                }

                if (!account.probeMessage.isNullOrBlank()) {
                    Text(
                        text = account.probeMessage.orEmpty(),
                        style = NnDeskTheme.typography.xs,
                        color = if (account.probeLatencyMs != null) colors.success else colors.warning,
                    )
                }

                OutlinedTextField(
                    value = usernameDraft,
                    onValueChange = { usernameDraft = it },
                    singleLine = true,
                    label = { Text("账号用户名") },
                    textStyle = NnDeskTheme.typography.body.copy(color = colors.foreground),
                    modifier = Modifier.fillMaxWidth(),
                )

                OutlinedTextField(
                    value = passwordDraft,
                    onValueChange = { passwordDraft = it },
                    singleLine = true,
                    label = { Text("密码") },
                    visualTransformation = PasswordVisualTransformation(),
                    textStyle = NnDeskTheme.typography.body.copy(color = colors.foreground),
                    modifier = Modifier.fillMaxWidth(),
                )

                if (!account.errorMessage.isNullOrBlank()) {
                    Text(
                        text = account.errorMessage.orEmpty(),
                        style = NnDeskTheme.typography.xs,
                        color = colors.danger,
                    )
                }

                PrimaryActionButton(
                    text = when {
                        account.authenticating -> "正在验证…"
                        registerMode -> "注册并同步电脑"
                        else -> "登录并同步电脑"
                    },
                    enabled = !account.authenticating,
                    onClick = {
                        commitAccessKey()
                        if (registerMode) {
                            bridge.registerAccount(
                                serverUrlDraft,
                                usernameDraft,
                                passwordDraft,
                                null,
                            )
                        } else {
                            bridge.loginAccount(serverUrlDraft, usernameDraft, passwordDraft)
                        }
                    },
                    modifier = Modifier.fillMaxWidth(),
                )

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text(
                        text = "不登录也可口令直连",
                        style = NnDeskTheme.typography.xs,
                        color = colors.subtle,
                    )
                    Box(
                        modifier = Modifier
                            .defaultMinSize(minHeight = NnDeskTheme.spacing.minTouchTarget)
                            .clickable(role = Role.Button) { registerMode = !registerMode }
                            .padding(horizontal = 6.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            text = if (registerMode) "已有账号？去登录" else "注册新账号",
                            style = NnDeskTheme.typography.smMedium,
                            color = colors.accent,
                        )
                    }
                }
            }
        }

        // 2. 远控与交互默认偏好分组
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(shapes.card)
                .background(colors.surface)
                .border(1.dp, colors.border, shapes.card)
                .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                text = "远控与交互偏好",
                style = NnDeskTheme.typography.heading,
                color = colors.foreground,
            )

            Text(text = "外观主题", style = NnDeskTheme.typography.smMedium, color = colors.muted)
            SegmentedOptionRow(
                options = listOf(
                    NnDeskThemeMode.SYSTEM to "跟随系统",
                    NnDeskThemeMode.LIGHT to "浅色",
                    NnDeskThemeMode.DARK to "深色",
                ),
                selected = prefs.themeMode,
                onSelect = bridge::updateThemeMode,
            )

            Text(text = "默认操控模式", style = NnDeskTheme.typography.smMedium, color = colors.muted)
            SegmentedOptionRow(
                options = listOf(
                    SessionInteractionMode.POINTER to "鼠标指针",
                    SessionInteractionMode.TOUCH to "触屏直点",
                    SessionInteractionMode.SCROLL to "单指滚屏",
                ),
                selected = prefs.defaultInteractionMode,
                onSelect = { mode ->
                    bridge.updatePreferences { it.copy(defaultInteractionMode = mode) }
                },
            )

            HorizontalDivider(thickness = 1.dp, color = colors.border)

            SettingSwitchRow(
                title = "进入远控自动横屏",
                subtitle = "进入会话自动切换横屏全画面，退出恢复竖屏",
                checked = prefs.defaultLandscape,
                onCheckedChange = { checked ->
                    bridge.updatePreferences { it.copy(defaultLandscape = checked) }
                },
            )
            SettingSwitchRow(
                title = "进入远控默认开启声音",
                subtitle = "连接成功后实时播放被控电脑 Opus 音频流",
                checked = prefs.defaultAudioEnabled,
                onCheckedChange = { checked ->
                    bridge.updatePreferences { it.copy(defaultAudioEnabled = checked) }
                },
            )
            SettingSwitchRow(
                title = "粘贴板口令自动拆填",
                subtitle = "聚焦口令框或粘贴整段文案时自动拆分票据与验证码",
                checked = prefs.autoReadClipboardTicket,
                onCheckedChange = { checked ->
                    bridge.updatePreferences { it.copy(autoReadClipboardTicket = checked) }
                },
            )
            SettingSwitchRow(
                title = "减少动态效果",
                subtitle = "关闭过渡动画以获得瞬时界面切换",
                checked = prefs.reduceMotion,
                onCheckedChange = { checked ->
                    bridge.updatePreferences { it.copy(reduceMotion = checked) }
                },
            )
        }

        // 3. 网络与安全分组
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(shapes.card)
                .background(colors.surface)
                .border(1.dp, colors.border, shapes.card)
                .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(
                text = "网络与安全",
                style = NnDeskTheme.typography.heading,
                color = colors.foreground,
            )

            HorizontalDivider(thickness = 1.dp, color = colors.border)

            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .defaultMinSize(minHeight = NnDeskTheme.spacing.minTouchTarget)
                    .clip(shapes.ctrl)
                    .clickable(
                        enabled = state.localEndpointId.isNotEmpty(),
                        role = Role.Button,
                    ) {
                        bridge.copyTextToClipboard("本机主控节点标识", state.localEndpointId)
                    }
                    .padding(vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "本机主控节点标识（点击复制）",
                        style = NnDeskTheme.typography.bodyMedium,
                        color = colors.foreground,
                    )
                    Text(
                        text = if (state.localEndpointId.isEmpty()) "正在初始化节点密钥…" else shortenEndpointId(state.localEndpointId),
                        style = NnDeskTheme.typography.monoXs,
                        color = colors.subtle,
                    )
                }
                Text(
                    text = "复制",
                    style = NnDeskTheme.typography.smMedium,
                    color = colors.accent,
                )
            }

            OutlineActionButton(
                text = "导出并分享诊断日志",
                onClick = bridge::exportAndShareDiagnostics,
                modifier = Modifier.fillMaxWidth(),
            )
        }

        Text(
            text = "nnDesk Mobile v${BuildConfig.VERSION_NAME}",
            style = NnDeskTheme.typography.xs,
            color = colors.subtle,
            textAlign = TextAlign.Center,
            modifier = Modifier.fillMaxWidth().padding(vertical = 4.dp),
        )
        Spacer(modifier = Modifier.height(6.dp))
    }

    if (confirmLogout) {
        ConfirmActionDialog(
            title = "退出登录并解绑凭证",
            message = "退出后将立即通知服务端吊销本手机的同账号免密信任凭证，后续连接需重新验证。",
            confirmLabel = "退出登录",
            onConfirm = {
                bridge.logoutAccount()
                confirmLogout = false
            },
            onDismiss = { confirmLogout = false },
        )
    }
}
