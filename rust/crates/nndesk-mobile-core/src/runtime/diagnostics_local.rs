//! 移动端「我的」页无目标本机单端网络环境预检与单端 AI 排障提示词组装（从 `diagnostics.rs` 拆出以保持单文件 <= 500 行）：
//! - 实时并发执行四服异源 STUN 探测与本机网卡/TUN/代理嗅探；
//! - 直接调用 `nndesk_domain::diagnose_local_env` 与 `build_local_ai_troubleshoot_prompt`，
//!   彻底根除未连接远端设备时套用双端诊断造成的虚假“运营商大内网 / 被控端缺少公网 IPv6”误报。
//!
//! @author kongweiguang

use nndesk_domain::{
    AiPromptRole, PeerNetEnvSnapshot, ProxyRuleFlavor, TransportPathKind, build_fake_ip_filter,
    build_local_ai_troubleshoot_prompt, build_proxy_direct_rules, diagnose_local_env,
};

use crate::{
    error::MobileError,
    runtime::MobileCoreRuntime,
    types::{
        MobileDiagHealthLevel, MobileLinkDiagnosis, MobileLinkPathMode, MobileLinkQualityVerdict,
        MobileLinkRootCause, MobileNatTopologyKind, MobilePeerNetEnv,
    },
};

/// 将本机单端网络环境快照与自建服务器/中继列表拼装为诚实的单端 `MobileLinkDiagnosis`（纯函数可测核心）。
///
/// 设计原因与约束：
/// - 未连接远端被控设备时严禁伪造 `remote_env` 喂给双端 `diagnose_link`，一律由 `diagnose_local_env` 产出结论；
/// - AI Agent 与对话向导两份提示词均调用 `build_local_ai_troubleshoot_prompt` 生成，保证与界面卡片结论 100% 同源。
pub fn build_mobile_local_link_diagnosis(
    local_env: &PeerNetEnvSnapshot,
    probed: bool,
    local_addr: Option<String>,
    home_relay_url: Option<String>,
    endpoints: &[String],
    host_os_label: &str,
) -> MobileLinkDiagnosis {
    let local_diag = diagnose_local_env(local_env, probed);
    let clash_mihomo_rules = build_proxy_direct_rules(ProxyRuleFlavor::ClashMihomo, endpoints);
    let clash_fake_ip_filter = build_fake_ip_filter(endpoints);
    let surge_rules = build_proxy_direct_rules(ProxyRuleFlavor::Surge, endpoints);
    let sing_box_rules = build_proxy_direct_rules(ProxyRuleFlavor::SingBox, endpoints);
    let ai_agent_prompt = build_local_ai_troubleshoot_prompt(
        AiPromptRole::Agent,
        local_env,
        &local_diag,
        endpoints,
        host_os_label,
    );
    let ai_chat_prompt = build_local_ai_troubleshoot_prompt(
        AiPromptRole::Chat,
        local_env,
        &local_diag,
        endpoints,
        host_os_label,
    );

    let mut local_dto = MobilePeerNetEnv::from(local_env);
    local_dto.nat_label_zh = local_env.nat_kind.local_label_zh(probed).to_owned();
    let remote_dto = MobilePeerNetEnv {
        nat_kind: MobileNatTopologyKind::Unknown,
        nat_label_zh: "未连接远端设备".to_owned(),
        ..MobilePeerNetEnv::default()
    };

    MobileLinkDiagnosis {
        cause: MobileLinkRootCause::from(local_diag.cause),
        level: MobileDiagHealthLevel::from(local_diag.level),
        quality_verdict: MobileLinkQualityVerdict::Good,
        headline: local_diag.headline,
        detail: local_diag.detail,
        suggest_guides: local_diag.suggest_guides,
        path_mode: MobileLinkPathMode::Unknown,
        remote_addr: home_relay_url,
        local_addr,
        rtt_avg_ms: 0,
        rtt_min_ms: 0,
        rtt_max_ms: 0,
        jitter_ms: 0,
        uplink_mbps: 0.0,
        downlink_mbps: 0.0,
        loss_percent: 0.0,
        same_lan_missed: false,
        local_env: local_dto,
        remote_env: remote_dto,
        clash_mihomo_rules,
        clash_fake_ip_filter,
        surge_rules,
        sing_box_rules,
        ai_agent_prompt,
        ai_chat_prompt,
    }
}

impl MobileCoreRuntime {
    /// 面向「我的」页的无目标本机网络环境实时体检：
    /// 并发执行真实四服 STUN 探测与本机网卡/TUN/代理检测，输出单端白话结论、直连规则与单端 AI 排障提示词。
    pub(crate) async fn diagnose_local_link_inner(
        &self,
    ) -> Result<MobileLinkDiagnosis, MobileError> {
        let (local_env, probed) = self.transport_hub.sample_fresh_local_net_env(true).await;
        let relay_snap = self
            .transport_hub
            .current_transport()
            .relay_connection_snapshot();
        let local_addrs =
            nndesk_application::ports::transport::TransportEndpoint::local_direct_addrs(
                self.transport_hub.as_ref(),
            );
        let local_addr = nndesk_transport::stats::select_local_display_ip(
            TransportPathKind::DirectWan,
            &local_addrs,
        )
        .or_else(|| {
            nndesk_transport::stats::select_local_display_ip(
                TransportPathKind::DirectLan,
                &local_addrs,
            )
        });
        let endpoints = self.collect_diagnostic_endpoints(None);
        let os_label = if self.client_os.eq_ignore_ascii_case("android") {
            "Android"
        } else {
            "iOS"
        };
        Ok(build_mobile_local_link_diagnosis(
            &local_env,
            probed,
            local_addr,
            relay_snap.home_relay_url,
            &endpoints,
            os_label,
        ))
    }
}
