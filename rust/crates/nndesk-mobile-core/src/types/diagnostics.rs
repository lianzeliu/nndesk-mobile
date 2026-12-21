//! 无感白话链路诊断（8 分支优先级归因、Clash/Mihomo/Surge/sing-box 直连规则与双角色 AI 排障提示词）UniFFI 契约。
//!
//! @author kongweiguang

use nndesk_domain::{
    DiagHealthLevel, LinkPathMode, LinkQualityVerdict, LinkRootCause, NatTopologyKind,
    PeerNetEnvSnapshot,
};

/// 链路诊断健康等级。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, uniffi::Enum)]
pub enum MobileDiagHealthLevel {
    #[default]
    Good,
    Warning,
    Critical,
}

impl From<DiagHealthLevel> for MobileDiagHealthLevel {
    /// 从领域层 `DiagHealthLevel` 转换。
    fn from(value: DiagHealthLevel) -> Self {
        match value {
            DiagHealthLevel::Good => Self::Good,
            DiagHealthLevel::Warning => Self::Warning,
            DiagHealthLevel::Critical => Self::Critical,
        }
    }
}

/// 单端 NAT 拓扑类型。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, uniffi::Enum)]
pub enum MobileNatTopologyKind {
    Cone,
    Symmetric,
    UdpBlocked,
    #[default]
    Unknown,
}

impl From<NatTopologyKind> for MobileNatTopologyKind {
    /// 从领域层 `NatTopologyKind` 转换。
    fn from(value: NatTopologyKind) -> Self {
        match value {
            NatTopologyKind::Cone => Self::Cone,
            NatTopologyKind::Symmetric => Self::Symmetric,
            NatTopologyKind::UdpBlocked => Self::UdpBlocked,
            NatTopologyKind::Unknown => Self::Unknown,
        }
    }
}

/// 链路实际传输路径模式。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, uniffi::Enum)]
pub enum MobileLinkPathMode {
    Lan,
    DirectIpv4,
    DirectIpv6,
    Relay,
    #[default]
    Unknown,
}

impl From<LinkPathMode> for MobileLinkPathMode {
    /// 从领域层 `LinkPathMode` 转换。
    fn from(value: LinkPathMode) -> Self {
        match value {
            LinkPathMode::Lan => Self::Lan,
            LinkPathMode::DirectIpv4 => Self::DirectIpv4,
            LinkPathMode::DirectIpv6 => Self::DirectIpv6,
            LinkPathMode::Relay => Self::Relay,
            LinkPathMode::Unknown => Self::Unknown,
        }
    }
}

/// 8 分支优先级链路归因根因枚举。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, uniffi::Enum)]
pub enum MobileLinkRootCause {
    #[default]
    DirectHealthy,
    SameLanMissed,
    LocalTunHijack,
    RemoteTunHijack,
    Ipv6FirewallBlocked,
    UdpBlocked,
    BothSymmetricNat,
    SingleSymmetricNat,
    CgnatWithoutIpv6,
}

impl From<LinkRootCause> for MobileLinkRootCause {
    /// 从领域层 `LinkRootCause` 转换。
    fn from(value: LinkRootCause) -> Self {
        match value {
            LinkRootCause::DirectHealthy => Self::DirectHealthy,
            LinkRootCause::SameLanMissed => Self::SameLanMissed,
            LinkRootCause::LocalTunHijack => Self::LocalTunHijack,
            LinkRootCause::RemoteTunHijack => Self::RemoteTunHijack,
            LinkRootCause::Ipv6FirewallBlocked => Self::Ipv6FirewallBlocked,
            LinkRootCause::UdpBlocked => Self::UdpBlocked,
            LinkRootCause::BothSymmetricNat => Self::BothSymmetricNat,
            LinkRootCause::SingleSymmetricNat => Self::SingleSymmetricNat,
            LinkRootCause::CgnatWithoutIpv6 => Self::CgnatWithoutIpv6,
        }
    }
}

/// 时延/抖动/带宽质量评价等级。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, uniffi::Enum)]
pub enum MobileLinkQualityVerdict {
    #[default]
    Good,
    SevereJitterOrLoss,
    HighLatency,
    LowBandwidth,
}

impl From<LinkQualityVerdict> for MobileLinkQualityVerdict {
    /// 从领域层 `LinkQualityVerdict` 转换。
    fn from(value: LinkQualityVerdict) -> Self {
        match value {
            LinkQualityVerdict::Good => Self::Good,
            LinkQualityVerdict::SevereJitterOrLoss => Self::SevereJitterOrLoss,
            LinkQualityVerdict::HighLatency => Self::HighLatency,
            LinkQualityVerdict::LowBandwidth => Self::LowBandwidth,
        }
    }
}

/// 单端（手机本机或被控电脑）网络与采集环境快照。
#[derive(Clone, Debug, Default, Eq, PartialEq, uniffi::Record)]
pub struct MobilePeerNetEnv {
    pub nat_kind: MobileNatTopologyKind,
    pub nat_label_zh: String,
    pub has_global_ipv6: bool,
    pub tun_interface: Option<String>,
    pub proxy_detected: bool,
    pub hw_encode: bool,
    pub capture_backend: String,
    pub missing_permissions: Vec<String>,
}

impl From<&PeerNetEnvSnapshot> for MobilePeerNetEnv {
    /// 从领域层 `PeerNetEnvSnapshot` 转换并附带中文白话 NAT 标签。
    fn from(env: &PeerNetEnvSnapshot) -> Self {
        Self {
            nat_kind: MobileNatTopologyKind::from(env.nat_kind),
            nat_label_zh: env.nat_kind.label_zh().to_owned(),
            has_global_ipv6: env.has_global_ipv6,
            tun_interface: env.tun_interface.clone(),
            proxy_detected: env.proxy_detected,
            hw_encode: env.hw_encode,
            capture_backend: env.capture_backend.clone(),
            missing_permissions: env.missing_permissions.clone(),
        }
    }
}

/// 移动端一键无感白话链路诊断完整输出（供控制中心连接头栏与「我的」页直接渲染与复制）。
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct MobileLinkDiagnosis {
    pub cause: MobileLinkRootCause,
    pub level: MobileDiagHealthLevel,
    pub quality_verdict: MobileLinkQualityVerdict,
    pub headline: String,
    pub detail: String,
    pub suggest_guides: bool,
    pub path_mode: MobileLinkPathMode,
    pub remote_addr: Option<String>,
    pub local_addr: Option<String>,
    pub rtt_avg_ms: i32,
    pub rtt_min_ms: i32,
    pub rtt_max_ms: i32,
    pub jitter_ms: i32,
    pub uplink_mbps: f32,
    pub downlink_mbps: f32,
    pub loss_percent: f32,
    pub same_lan_missed: bool,
    pub local_env: MobilePeerNetEnv,
    pub remote_env: MobilePeerNetEnv,
    /// Clash / Clash Verge / Mihomo `DIRECT` + `fake-ip-filter` 完整规则片段。
    pub clash_mihomo_rules: String,
    /// 单独的 Clash `dns.fake-ip-filter` 列表片段。
    pub clash_fake_ip_filter: String,
    /// Surge / Loon 直连规则片段。
    pub surge_rules: String,
    /// sing-box JSON 直连规则片段。
    pub sing_box_rules: String,
    /// 面向带文件/终端权限 AI Agent 的「先备份再自动改配并验证」排障提示词。
    pub ai_agent_prompt: String,
    /// 面向 ChatGPT / Claude / DeepSeek 对话助手的分步排障向导提示词。
    pub ai_chat_prompt: String,
}
