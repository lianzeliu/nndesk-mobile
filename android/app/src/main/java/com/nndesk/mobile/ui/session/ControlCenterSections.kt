// @author kongweiguang
package com.nndesk.mobile.ui.session

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ContentPaste
import androidx.compose.material.icons.outlined.FolderOpen
import androidx.compose.material.icons.outlined.Keyboard
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.ScreenRotation
import androidx.compose.material.icons.outlined.SwapHoriz
import androidx.compose.material.icons.outlined.ZoomOutMap
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import com.nndesk.mobile.bridge.RemoteSessionController
import com.nndesk.mobile.bridge.RemoteSessionUiState
import com.nndesk.mobile.bridge.StreamQualityTier
import com.nndesk.mobile.theme.NnDeskTheme

/**
 * 控制中心下半部「画质与高刷帧率」及「声音、动态录音权限与隐私安全」真实闭环分区（`ControlCenterSections.kt`）：
 * - 帧率档位严格依据本机真实最高刷新率（`deviceMaxRefreshHz`）动态渲染 `30 / 60 / 90 / 120 fps`；
 * - 开启「麦克风语音」时按需发起 `RECORD_AUDIO` 运行时权限申请，拒绝时绝不崩溃，原地给出友好引导与跳转设置入口；
 * - 完整闭环：本地静音、被控端静音运行、被控端防窥黑屏、结束自动锁屏、发送 `Ctrl+Alt+Del` 与 HUD 开关。
 */
@Composable
internal fun ControlCenterQualityAndSecuritySections(
    uiState: RemoteSessionUiState,
    deviceMaxRefreshHz: Float,
    showTelemetryPill: Boolean,
    controller: RemoteSessionController,
    onToggleTelemetryPill: (Boolean) -> Unit,
    onDismissSheet: () -> Unit,
    longPressDragEnabled: Boolean = false,
    onToggleLongPressDrag: (Boolean) -> Unit = {},
) {
    val context = LocalContext.current
    val haptics = LocalHapticFeedback.current
    val colors = NnDeskTheme.colors
    val typography = NnDeskTheme.typography
    val shapes = NnDeskTheme.shapes
    val metrics = NnDeskTheme.metrics

    var micPermissionDeniedHint by remember { mutableStateOf(false) }
    val micPermissionLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.RequestPermission(),
    ) { granted ->
        if (granted) {
            micPermissionDeniedHint = false
            controller.setMicPassthrough(true)
        } else {
            micPermissionDeniedHint = true
            controller.setMicPassthrough(false)
        }
    }

    val supportedFps = remember(deviceMaxRefreshHz) {
        SessionViewportGeometry.computeSupportedFpsTiers(deviceMaxRefreshHz)
    }

    // 分区 5：画质与帧率
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(text = "画质与帧率", style = typography.smMedium, color = colors.muted)

        val qualityOptions = listOf(
            StreamQualityTier.AUTO to "自动",
            StreamQualityTier.ULTRA to "原画",
            StreamQualityTier.HD to "超清",
            StreamQualityTier.SMOOTH to "流畅",
        )
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            qualityOptions.forEach { (tier, label) ->
                SelectableChipButton(
                    text = label,
                    selected = uiState.qualityTier == tier,
                    modifier = Modifier.weight(1f),
                    onClick = { controller.setStreamQuality(tier, uiState.targetFps) },
                )
            }
        }

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            supportedFps.forEach { fps ->
                SelectableChipButton(
                    text = "${fps}fps",
                    selected = uiState.targetFps == fps,
                    modifier = Modifier.weight(1f),
                    onClick = { controller.setStreamQuality(uiState.qualityTier, fps) },
                )
            }
        }

        ControlSwitchRow(
            title = "强制安全中转",
            subtitle = "跨运营商丢包卡顿时切换加密中继提升流畅度",
            checked = uiState.forceRelay,
            onCheckedChange = { controller.setForceRelay(it) },
        )
    }

    HorizontalDivider(color = colors.border)

    // 分区 6：声音与隐私安全
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(text = "声音与隐私安全", style = typography.smMedium, color = colors.muted)

        ControlSwitchRow(
            title = "本地静音",
            subtitle = "关闭本手机外放远端电脑声音",
            checked = uiState.localAudioMuted,
            onCheckedChange = { controller.setLocalAudioMuted(it) },
        )

        ControlSwitchRow(
            title = "麦克风语音",
            subtitle = "将手机麦克风实时编码传输至远端电脑",
            checked = uiState.micPassthroughEnabled,
            enabled = uiState.capabilities.supportsMicPassthrough && uiState.canMutateRemote,
            onCheckedChange = { wantEnable ->
                if (!wantEnable) {
                    micPermissionDeniedHint = false
                    controller.setMicPassthrough(false)
                } else {
                    val granted = ContextCompat.checkSelfPermission(
                        context,
                        Manifest.permission.RECORD_AUDIO,
                    ) == PackageManager.PERMISSION_GRANTED
                    if (granted) {
                        micPermissionDeniedHint = false
                        controller.setMicPassthrough(true)
                    } else {
                        micPermissionLauncher.launch(Manifest.permission.RECORD_AUDIO)
                    }
                }
            },
        )

        if (micPermissionDeniedHint) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(shapes.ctrl)
                    .background(colors.dangerSoft)
                    .border(metrics.hairline, colors.danger.copy(alpha = 0.35f), shapes.ctrl)
                    .padding(start = 10.dp, end = 2.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(
                    text = "未授予录音权限，麦克风未开启",
                    style = typography.xs,
                    color = colors.danger,
                    modifier = Modifier.weight(1f).padding(vertical = 8.dp),
                )
                Box(
                    modifier = Modifier
                        .defaultMinSize(minWidth = metrics.minTouchTarget, minHeight = metrics.minTouchTarget)
                        .clip(shapes.sm)
                        .clickable(role = Role.Button) {
                            runCatching {
                                val intent = Intent(
                                    Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                                    Uri.fromParts("package", context.packageName, null),
                                ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                                context.startActivity(intent)
                            }
                        }
                        .padding(horizontal = 8.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(text = "去设置", style = typography.xs, color = colors.accent)
                }
            }
        }

        ControlSwitchRow(
            title = "被控端静音运行",
            subtitle = "静音远端电脑物理音箱，手机端仍正常播放声音",
            checked = uiState.hostAudioMuted,
            enabled = uiState.capabilities.supportsHostMute && uiState.canMutateRemote,
            onCheckedChange = { controller.setHostMuted(it) },
        )

        ControlSwitchRow(
            title = "被控端防窥黑屏",
            subtitle = "在远端电脑物理屏幕铺设防窥黑幕保护隐私",
            checked = uiState.privacyScreenEnabled,
            enabled = uiState.capabilities.supportsPrivacyScreen && uiState.canMutateRemote,
            onCheckedChange = { controller.setPrivacyScreen(it) },
        )

        ControlSwitchRow(
            title = "结束自动锁屏",
            subtitle = "断开本次远控时自动锁定被控电脑系统桌面",
            checked = uiState.lockOnDisconnectEnabled,
            enabled = uiState.canMutateRemote,
            onCheckedChange = { controller.setLockOnDisconnect(it) },
        )

        ControlSwitchRow(
            title = "长按震动左键拖拽",
            subtitle = "指针/滚屏模式下按住 300ms 震动后滑动即可拖窗框选",
            checked = longPressDragEnabled,
            enabled = uiState.canMutateRemote,
            onCheckedChange = onToggleLongPressDrag,
        )

        ControlSwitchRow(
            title = "显示网络状态微胶囊",
            subtitle = "在右上角常驻展示 P2P/Relay · 延迟 · 帧率",
            checked = showTelemetryPill,
            onCheckedChange = onToggleTelemetryPill,
        )

        val canSendCad = uiState.capabilities.supportsCtrlAltDel && uiState.canMutateRemote
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = metrics.minTouchTarget)
                .clip(shapes.ctrl)
                .background(colors.surfaceSubtle)
                .border(metrics.hairline, colors.borderStrong, shapes.ctrl)
                .clickable(enabled = canSendCad, role = Role.Button) {
                    haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                    controller.sendCtrlAltDel()
                    onDismissSheet()
                },
            contentAlignment = Alignment.Center,
        ) {
            Text(
                text = "发送 Ctrl + Alt + Del",
                style = typography.bodyMedium,
                color = if (canSendCad) colors.foreground else colors.subtle,
            )
        }
    }
}

/**
 * 控制中心高频快捷工具矩阵（虚拟键盘 / 剪贴板 / 文件传输 / 端口映射 / 视图方向 / 画面刷新）。
 */
@Composable
internal fun QuickActionMatrixSection(
    landscapeLocked: Boolean,
    isCanvasZoomed: Boolean,
    canUseVirtualKeyboard: Boolean = true,
    canMutateRemote: Boolean = true,
    onVirtualKeyboard: () -> Unit,
    onSyncClipboard: () -> Unit,
    onOpenFileTransfer: () -> Unit,
    onToggleOrientation: () -> Unit,
    onRefreshIdr: () -> Unit,
    onResetZoom: () -> Unit,
    onOpenPortForward: (() -> Unit)? = null,
) {
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            QuickToolTile(Icons.Outlined.Keyboard, "虚拟键盘", Modifier.weight(1f), enabled = canUseVirtualKeyboard, onClick = onVirtualKeyboard)
            QuickToolTile(Icons.Outlined.ContentPaste, "剪贴板同步", Modifier.weight(1f), enabled = canMutateRemote, onClick = onSyncClipboard)
            QuickToolTile(Icons.Outlined.FolderOpen, "文件传输", Modifier.weight(1f), onClick = onOpenFileTransfer)
        }
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if (onOpenPortForward != null) {
                QuickToolTile(Icons.Outlined.SwapHoriz, "端口映射", Modifier.weight(1f), onClick = onOpenPortForward)
            }
            QuickToolTile(
                icon = Icons.Outlined.ScreenRotation,
                label = if (landscapeLocked) "切为竖屏" else "切为横屏",
                modifier = Modifier.weight(1f),
                onClick = onToggleOrientation,
            )
            if (isCanvasZoomed) {
                QuickToolTile(Icons.Outlined.ZoomOutMap, "复位视角", Modifier.weight(1f), onClick = onResetZoom)
            } else {
                QuickToolTile(Icons.Outlined.Refresh, "刷新画面", Modifier.weight(1f), onClick = onRefreshIdr)
            }
        }
    }
}

@Composable
private fun QuickToolTile(
    icon: ImageVector,
    label: String,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    onClick: () -> Unit,
) {
    val colors = NnDeskTheme.colors
    val typography = NnDeskTheme.typography
    val shapes = NnDeskTheme.shapes
    val metrics = NnDeskTheme.metrics

    Column(
        modifier = modifier
            .heightIn(min = 56.dp)
            .clip(shapes.ctrl)
            .background(colors.surfaceSubtle)
            .border(metrics.hairline, colors.border, shapes.ctrl)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .padding(vertical = 8.dp, horizontal = 4.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        Icon(
            imageVector = icon,
            contentDescription = label,
            tint = if (enabled) colors.foreground else colors.subtle,
            modifier = Modifier.size(20.dp),
        )
        Spacer(modifier = Modifier.height(4.dp))
        Text(
            text = label,
            style = typography.micro,
            color = if (enabled) colors.foreground else colors.subtle,
            maxLines = 1,
        )
    }
}
