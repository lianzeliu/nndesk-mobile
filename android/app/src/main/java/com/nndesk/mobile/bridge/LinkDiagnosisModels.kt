// @author kongweiguang
package com.nndesk.mobile.bridge

import androidx.compose.runtime.Immutable
import com.nndesk.mobile.core.MobileDiagHealthLevel
import com.nndesk.mobile.core.MobileLinkDiagnosis
import com.nndesk.mobile.core.MobileLinkPathMode
import com.nndesk.mobile.core.MobilePeerNetEnv

/**
 * 链路体检健康级别，驱动白话诊断卡片的状态色与图标映射（100% 读取 `NnDeskTheme.colors`）。
 */
enum class LinkDiagHealthUi {
    GOOD,
    WARNING,
    CRITICAL,
}

/**
 * 代理直连规则输出风格，供「复制代理规则」在 Clash/Mihomo、Surge 与 Sing-box 间切换。
 */
enum class ProxyRuleFlavorUi(val label: String) {
    CLASH_MIHOMO("Clash/Mihomo"),
    SURGE("Surge"),
    SING_BOX("Sing-box"),
}

/**
 * AI 排障提示词角色，供「复制 AI 排障提示词」在 Agent 自动改配与对话向导间切换。
 */
enum class AiPromptRoleUi(val label: String) {
    AGENT("Agent 自动改配"),
    CHAT("对话排障向导"),
}

/**
 * 本端或对端网络/采集环境快照（对齐 `MobilePeerNetEnv`）。
 */
@Immutable
data class PeerNetEnvUi(
    val natLabelZh: String = "未知 NAT",
    val hasGlobalIpv6: Boolean = false,
    val tunInterface: String? = null,
    val proxyDetected: Boolean = false,
    val hwEncode: Boolean = false,
    val captureBackend: String = "",
    val missingPermissions: List<String> = emptyList(),
)

/**
 * 白话链路诊断报告 UI 模型（对齐 `MobileLinkDiagnosis`，供会话控制中心头栏与「我的」页共享复用）。
 */
@Immutable
data class LinkDiagnosisUi(
    val level: LinkDiagHealthUi = LinkDiagHealthUi.GOOD,
    val pathLabel: String = "直连检测中",
    val hasRemotePeer: Boolean = true,
    val headline: String = "",
    val detail: String = "",
    val suggestGuides: Boolean = false,
    val remoteAddr: String? = null,
    val localAddr: String? = null,
    val rttAvgMs: Int = 0,
    val rttMinMs: Int = 0,
    val rttMaxMs: Int = 0,
    val jitterMs: Int = 0,
    val uplinkMbps: Float = 0f,
    val downlinkMbps: Float = 0f,
    val lossPercent: Float = 0f,
    val localEnv: PeerNetEnvUi = PeerNetEnvUi(),
    val remoteEnv: PeerNetEnvUi = PeerNetEnvUi(),
    val clashMihomoRules: String = "",
    val clashFakeIpFilter: String = "",
    val surgeRules: String = "",
    val singBoxRules: String = "",
    val aiAgentPrompt: String = "",
    val aiChatPrompt: String = "",
) {
    /**
     * 按选定代理软件风格生成可直接粘贴的直连规则文本（Clash/Mihomo 对齐 iOS 幂等守卫，避免重复拼接两份 `fake-ip-filter`）。
     */
    fun proxyRulesFor(flavor: ProxyRuleFlavorUi): String =
        when (flavor) {
            ProxyRuleFlavorUi.CLASH_MIHOMO -> {
                val base = clashMihomoRules.trim()
                val fakeIp = clashFakeIpFilter.trim()
                when {
                    fakeIp.isEmpty() || base.contains("fake-ip-filter", ignoreCase = true) -> base
                    base.isEmpty() -> "dns:\n  fake-ip-filter:\n$fakeIp"
                    else -> "$base\n\ndns:\n  fake-ip-filter:\n$fakeIp"
                }
            }
            ProxyRuleFlavorUi.SURGE -> surgeRules.trim()
            ProxyRuleFlavorUi.SING_BOX -> singBoxRules.trim()
        }

    /** 按选定角色返回 AI 排障提示词文本。 */
    fun aiPromptFor(role: AiPromptRoleUi): String =
        when (role) {
            AiPromptRoleUi.AGENT -> aiAgentPrompt.trim()
            AiPromptRoleUi.CHAT -> aiChatPrompt.trim()
        }

    /** 生成精简的单行网络指标摘要（如 `12ms · 抖动 2ms · ↑18.4 / ↓64.2 Mbps`）。 */
    fun metricsSummary(): String = buildList {
        if (rttAvgMs > 0) add("RTT ${rttAvgMs}ms (${rttMinMs}-${rttMaxMs})")
        if (jitterMs > 0) add("抖动 ${jitterMs}ms")
        if (uplinkMbps > 0f || downlinkMbps > 0f) {
            add("↑${"%.1f".format(uplinkMbps)} / ↓${"%.1f".format(downlinkMbps)} Mbps")
        }
        if (lossPercent > 0.05f) add("丢包 ${"%.1f".format(lossPercent)}%")
    }.joinToString(" · ")
}

/**
 * 将 Rust UniFFI [MobilePeerNetEnv] 映射为不可变 UI 快照。
 */
fun MobilePeerNetEnv.toUiPeerNetEnv(): PeerNetEnvUi =
    PeerNetEnvUi(
        natLabelZh = natLabelZh,
        hasGlobalIpv6 = hasGlobalIpv6,
        tunInterface = tunInterface?.takeIf { it.isNotBlank() },
        proxyDetected = proxyDetected,
        hwEncode = hwEncode,
        captureBackend = captureBackend,
        missingPermissions = missingPermissions,
    )

/**
 * 将 Rust UniFFI [MobileLinkDiagnosis] 映射为跨页面共享的 [LinkDiagnosisUi]。
 */
fun MobileLinkDiagnosis.toUiDiagnosis(): LinkDiagnosisUi =
    LinkDiagnosisUi(
        level = when (level) {
            MobileDiagHealthLevel.GOOD -> LinkDiagHealthUi.GOOD
            MobileDiagHealthLevel.WARNING -> LinkDiagHealthUi.WARNING
            MobileDiagHealthLevel.CRITICAL -> LinkDiagHealthUi.CRITICAL
        },
        pathLabel = when (pathMode) {
            MobileLinkPathMode.LAN -> "局域网直连 (LAN)"
            MobileLinkPathMode.DIRECT_IPV4 -> "公网 IPv4 直连"
            MobileLinkPathMode.DIRECT_IPV6 -> "公网 IPv6 直连"
            MobileLinkPathMode.RELAY -> "加密中继转发 (Relay)"
            MobileLinkPathMode.UNKNOWN -> "本机网络环境体检"
        },
        hasRemotePeer = pathMode != MobileLinkPathMode.UNKNOWN,
        headline = headline,
        detail = detail,
        suggestGuides = suggestGuides,
        remoteAddr = remoteAddr?.takeIf { it.isNotBlank() },
        localAddr = localAddr?.takeIf { it.isNotBlank() },
        rttAvgMs = rttAvgMs,
        rttMinMs = rttMinMs,
        rttMaxMs = rttMaxMs,
        jitterMs = jitterMs,
        uplinkMbps = uplinkMbps,
        downlinkMbps = downlinkMbps,
        lossPercent = lossPercent,
        localEnv = localEnv.toUiPeerNetEnv(),
        remoteEnv = remoteEnv.toUiPeerNetEnv(),
        clashMihomoRules = clashMihomoRules,
        clashFakeIpFilter = clashFakeIpFilter,
        surgeRules = surgeRules,
        singBoxRules = singBoxRules,
        aiAgentPrompt = aiAgentPrompt,
        aiChatPrompt = aiChatPrompt,
    )
