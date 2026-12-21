//! 移动端 1.5s 无感双向链路诊断执行器与白话归因组装：
//! - 通过 `ControlRpcHub` 复用活跃远控会话或免视频轻量连接发送 `DiagProbeRequest`（4 轮微包 RTT/抖动采样 +
//!   独立纯上行 128 KiB 与纯下行 128 KiB 双步非对称突发测速），绝不与后台 `recv_control` 泵争抢流；
//! - 严格以 `PeerCapabilitiesExt(FEAT_DIAG_PROBE)` 为门禁：对未上报扩展能力或未支持该位的存量 `<= v0.1.10` 主机
//!   零探测帧平滑降级为实时传输统计诊断，绝不向旧版主机发送未知消息导致远控会话闪断；
//! - 每次探测超时或失败时自动清理 `ControlRpcHub::diag_waiters`，零表项泄漏。
//!
//! @author kongweiguang

use std::{
    net::{IpAddr, SocketAddr},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use nndesk_application::ports::transport::{PeerTransport, RelayPolicy, TransportEndpoint};
use nndesk_domain::{
    AiPromptRole, DeviceOs, LinkDiagReport, LinkPathMode, PeerNetEnvSnapshot,
    ProxyRuleFlavor, TransportPathKind, build_ai_troubleshoot_prompt, build_fake_ip_filter,
    build_proxy_direct_rules, compute_rtt_stats, diagnose_link, evaluate_link_quality,
    throughput_mbps,
};
use nndesk_protocol::{
    ControlMessage, FEAT_APPS_CATALOG_V2, FEAT_CURSOR_PRESENTATION, FEAT_DIAG_PROBE,
    FEAT_MOBILE_VIEWPORT_FIT, PeerCapabilitiesExtInfo, xorshift64_payload,
};

pub use crate::runtime::diagnostics_local::build_mobile_local_link_diagnosis;
use crate::{
    error::MobileError,
    runtime::{
        MobileCoreRuntime,
        control_rpc::{ControlRpcHub, DiagProbeReply},
    },
    session::MobileRemoteSession,
    types::{
        MobileDiagHealthLevel, MobileLinkDiagnosis, MobileLinkPathMode, MobileLinkQualityVerdict,
        MobileLinkRootCause, MobilePeerNetEnv, MobileToolTarget,
    },
};

static NEXT_DIAG_PROBE_ID: AtomicU64 = AtomicU64::new(1);
/// 单向突发测速载荷大小（128 KiB）：远小于 512 KiB 协议上限，3 Mbps 中继下约 340ms 完成，不挤占 Plane 2 视频。
const DIAG_BURST_BYTES: usize = 128 * 1024;
/// RTT 抖动采样微探针轮数。
const DIAG_RTT_ROUNDS: usize = 4;

/// 返回移动端主控节点对外宣告的 v3 扩展能力集合。
pub fn mobile_viewer_capabilities_ext() -> PeerCapabilitiesExtInfo {
    PeerCapabilitiesExtInfo {
        feature_bits: FEAT_DIAG_PROBE
            | FEAT_MOBILE_VIEWPORT_FIT
            | FEAT_APPS_CATALOG_V2
            | FEAT_CURSOR_PRESENTATION,
        hw_encode: false,
        capture_backend: String::new(),
    }
}

/// 由传输层 `TransportPathKind` 与活跃路径对端地址细分 `LinkPathMode`（区分 IPv4 与 IPv6 直连）。
pub fn infer_link_path_mode(
    path_kind: TransportPathKind,
    remote_addr: Option<&str>,
) -> LinkPathMode {
    match path_kind {
        TransportPathKind::DirectLan => LinkPathMode::Lan,
        TransportPathKind::Relay => LinkPathMode::Relay,
        TransportPathKind::Connecting => LinkPathMode::Unknown,
        TransportPathKind::DirectWan => match parse_ip_lossy(remote_addr) {
            Some(IpAddr::V6(v6)) if v6.to_ipv4_mapped().is_none() => LinkPathMode::DirectIpv6,
            _ => LinkPathMode::DirectIpv4,
        },
    }
}

fn parse_ip_lossy(raw: Option<&str>) -> Option<IpAddr> {
    let text = raw?.trim();
    text.parse::<SocketAddr>()
        .map(|s| s.ip())
        .or_else(|_| text.parse::<IpAddr>())
        .ok()
}

/// 将领域层 `LinkDiagReport` 与目标服务器/中继列表拼装为完整 `MobileLinkDiagnosis`。
pub fn build_mobile_link_diagnosis_from_report(
    report: &LinkDiagReport,
    remote_addr: Option<String>,
    local_addr: Option<String>,
    endpoints: &[String],
    host_os_label: &str,
) -> MobileLinkDiagnosis {
    let diagnosis = diagnose_link(report);
    let quality_verdict = evaluate_link_quality(report);
    let clash_mihomo_rules = build_proxy_direct_rules(ProxyRuleFlavor::ClashMihomo, endpoints);
    let clash_fake_ip_filter = build_fake_ip_filter(endpoints);
    let surge_rules = build_proxy_direct_rules(ProxyRuleFlavor::Surge, endpoints);
    let sing_box_rules = build_proxy_direct_rules(ProxyRuleFlavor::SingBox, endpoints);
    let ai_agent_prompt = build_ai_troubleshoot_prompt(
        AiPromptRole::Agent,
        report,
        &diagnosis,
        endpoints,
        host_os_label,
    );
    let ai_chat_prompt = build_ai_troubleshoot_prompt(
        AiPromptRole::Chat,
        report,
        &diagnosis,
        endpoints,
        host_os_label,
    );

    MobileLinkDiagnosis {
        cause: MobileLinkRootCause::from(diagnosis.cause),
        level: MobileDiagHealthLevel::from(diagnosis.level),
        quality_verdict: MobileLinkQualityVerdict::from(quality_verdict),
        headline: diagnosis.headline,
        detail: diagnosis.detail,
        suggest_guides: diagnosis.suggest_guides,
        path_mode: MobileLinkPathMode::from(report.path_mode),
        remote_addr,
        local_addr,
        rtt_avg_ms: report.rtt_avg_ms as i32,
        rtt_min_ms: report.rtt_min_ms as i32,
        rtt_max_ms: report.rtt_max_ms as i32,
        jitter_ms: report.jitter_ms as i32,
        uplink_mbps: report.uplink_mbps,
        downlink_mbps: report.downlink_mbps,
        loss_percent: report.loss_percent,
        same_lan_missed: report.same_lan_missed,
        local_env: MobilePeerNetEnv::from(&report.local_env),
        remote_env: MobilePeerNetEnv::from(&report.remote_env),
        clash_mihomo_rules,
        clash_fake_ip_filter,
        surge_rules,
        sing_box_rules,
        ai_agent_prompt,
        ai_chat_prompt,
    }
}

/// 链路诊断执行上下文（收敛入参个数，零 `#[allow]`）。
pub struct TransportDiagInput<'a> {
    pub transport: &'a dyn PeerTransport,
    pub rpc_hub: &'a ControlRpcHub,
    pub local_env: PeerNetEnvSnapshot,
    pub fallback_remote_env: PeerNetEnvSnapshot,
    pub fallback_rtt_samples: &'a [u32],
    pub local_addr: Option<String>,
    pub endpoints: &'a [String],
    pub host_os_label: &'a str,
}

/// 发送单轮 `DiagProbeRequest` 并在有界超时内等待回包；发送失败或超时必定回收 `diag_waiters` 中的 `probe_id`。
async fn send_and_await_diag_probe(
    transport: &dyn PeerTransport,
    rpc_hub: &ControlRpcHub,
    echo_bytes: u32,
    uplink_payload: Vec<u8>,
    timeout_budget: Duration,
) -> Option<(DiagProbeReply, u64)> {
    let probe_id = NEXT_DIAG_PROBE_ID.fetch_add(1, Ordering::Relaxed);
    let waiter = rpc_hub.register_diag_probe_waiter(probe_id);
    let send_us = now_unix_micros();
    if transport
        .send_control(&ControlMessage::DiagProbeRequest {
            probe_id,
            client_send_us: send_us,
            echo_bytes,
            uplink_payload,
        })
        .await
        .is_err()
    {
        rpc_hub.remove_diag_probe_waiter(probe_id);
        return None;
    }
    match tokio::time::timeout(timeout_budget, waiter).await {
        Ok(Ok(Ok(reply))) => {
            let elapsed_us = now_unix_micros().saturating_sub(reply.client_send_us);
            Some((reply, elapsed_us))
        }
        _ => {
            rpc_hub.remove_diag_probe_waiter(probe_id);
            None
        }
    }
}

/// 在已建立的 `PeerTransport` + `ControlRpcHub` 上执行有界双向探针诊断（对未宣告 `FEAT_DIAG_PROBE` 的旧版对端零发包安全降级）。
pub async fn execute_link_diagnosis_over_transport(
    input: TransportDiagInput<'_>,
) -> MobileLinkDiagnosis {
    let stats = input.transport.stats();
    let path_mode = infer_link_path_mode(stats.path_kind, stats.remote_addr.as_deref());
    let mut remote_env = input.fallback_remote_env;
    let mut rtt_samples = Vec::with_capacity(DIAG_RTT_ROUNDS);
    let mut uplink_mbps = stats.tx_bitrate_kbps as f32 / 1_000.0;
    let mut downlink_mbps = stats.rx_bitrate_kbps as f32 / 1_000.0;

    let maybe_ext = input
        .rpc_hub
        .wait_peer_capabilities_ext(Duration::from_millis(80))
        .await;
    // 严禁在 `maybe_ext.is_none()` 时盲发 `DiagProbeRequest`，防止 `<= v0.1.10` 旧版主机因未知枚举变体断开活跃会话
    let try_probe = maybe_ext
        .as_ref()
        .is_some_and(|ext| ext.supports(FEAT_DIAG_PROBE));

    if try_probe {
        for round in 0..DIAG_RTT_ROUNDS {
            match send_and_await_diag_probe(
                input.transport,
                input.rpc_hub,
                64,
                Vec::new(),
                Duration::from_millis(320),
            )
            .await
            {
                Some((reply, elapsed_us)) => {
                    let rtt_ms = ((elapsed_us + 500) / 1_000).max(1) as u32;
                    rtt_samples.push(rtt_ms);
                    remote_env = reply.host_env;
                }
                None if round == 0 => break,
                None => {}
            }
        }

        if !rtt_samples.is_empty() {
            let base_rtt_us = u64::from(rtt_samples.iter().copied().min().unwrap_or(1)) * 1_000;

            // 第 1 步：纯上行突发测速（128 KiB 上行抗压缩载荷，0 字节回显），独立测出真实上行瓶颈吞吐
            let up_seed = NEXT_DIAG_PROBE_ID.load(Ordering::Relaxed) ^ 0x9E37_79B9_7F4A_7C15;
            let up_payload = xorshift64_payload(up_seed, DIAG_BURST_BYTES);
            if let Some((up_reply, up_total_us)) = send_and_await_diag_probe(
                input.transport,
                input.rpc_hub,
                0,
                up_payload,
                Duration::from_millis(650),
            )
            .await
            {
                let up_xfer_us = up_total_us.saturating_sub(base_rtt_us).max(100);
                uplink_mbps = throughput_mbps(DIAG_BURST_BYTES as u64, up_xfer_us);
                remote_env = up_reply.host_env;
            }

            // 第 2 步：纯下行突发测速（0 字节上行载荷，128 KiB 下行回显），独立测出真实下行瓶颈吞吐
            if let Some((down_reply, down_total_us)) = send_and_await_diag_probe(
                input.transport,
                input.rpc_hub,
                DIAG_BURST_BYTES as u32,
                Vec::new(),
                Duration::from_millis(650),
            )
            .await
                && down_reply.downlink_bytes > 0
            {
                let down_xfer_us = down_total_us.saturating_sub(base_rtt_us).max(100);
                downlink_mbps = throughput_mbps(down_reply.downlink_bytes as u64, down_xfer_us);
                remote_env = down_reply.host_env;
            }
        }
    }

    let rtt_stats = if !rtt_samples.is_empty() {
        compute_rtt_stats(&rtt_samples)
    } else if !input.fallback_rtt_samples.is_empty() {
        compute_rtt_stats(input.fallback_rtt_samples)
    } else if stats.rtt_ms > 0 {
        compute_rtt_stats(&[stats.rtt_ms])
    } else {
        compute_rtt_stats(&[])
    };

    // 对端活跃地址是私网/本地地址却没走局域网直连，判定同局域网漏直连（无局域网发现，靠地址本身判定）。
    let same_lan_missed = path_mode != LinkPathMode::Lan
        && stats.remote_addr.as_deref().is_some_and(|raw| {
            raw.trim().parse::<SocketAddr>().is_ok_and(|sock| match sock.ip() {
                IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
                IpAddr::V6(v6) => {
                    v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local()
                }
            })
        });
    let report = LinkDiagReport {
        path_mode,
        rtt_avg_ms: rtt_stats.avg_ms,
        rtt_min_ms: rtt_stats.min_ms,
        rtt_max_ms: rtt_stats.max_ms,
        jitter_ms: rtt_stats.jitter_ms,
        uplink_mbps,
        downlink_mbps,
        loss_percent: stats.packet_loss_pct,
        local_env: input.local_env,
        remote_env,
        same_lan_missed,
    };
    build_mobile_link_diagnosis_from_report(
        &report,
        stats.remote_addr,
        input.local_addr,
        input.endpoints,
        input.host_os_label,
    )
}

impl MobileCoreRuntime {
    /// 收集当前已配置的自建服务器 URL、自定义中继 URL 与可选附加中继，供直连规则与 AI 提示词生成。
    pub(crate) fn collect_diagnostic_endpoints(&self, extra_relay: Option<&str>) -> Vec<String> {
        let mut out = Vec::new();
        let acct = self.account.snapshot();
        if !acct.server_url.trim().is_empty() {
            out.push(acct.server_url);
        }
        let relay_policy = self
            .cached_settings
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .relay_policy
            .clone();
        if let RelayPolicy::Custom(urls) = relay_policy {
            out.extend(urls);
        }
        if let Some(url) = extra_relay.filter(|s| !s.trim().is_empty()) {
            out.push(url.to_owned());
        }
        if let Some(home) = self
            .transport_hub
            .current_transport()
            .relay_connection_snapshot()
            .home_relay_url
        {
            out.push(home);
        }
        out
    }

    /// 按会话句柄执行活跃远控会话的无感白话链路诊断。
    pub(crate) async fn diagnose_session_link_by_handle_inner(
        &self,
        session_handle: i64,
    ) -> Result<MobileLinkDiagnosis, MobileError> {
        let sess = self
            .live_sessions()
            .into_iter()
            .find(|s| s.native_handle() == session_handle)
            .ok_or_else(|| MobileError::NotFound {
                reason: "未找到指定的活跃远控会话句柄".to_owned(),
            })?;
        sess.diagnose_session_link_inner().await
    }

    /// 针对指定远端设备执行无感白话链路诊断：优先复用同目标活跃远控会话，否则走已完成 v3 能力探测的免视频轻量连接。
    pub(crate) async fn diagnose_device_link_inner(
        &self,
        target: &MobileToolTarget,
    ) -> Result<MobileLinkDiagnosis, MobileError> {
        if let Some(sess) = self.find_matching_live_session(target)
            && sess.active_transport().is_some()
        {
            return sess.diagnose_session_link_inner().await;
        }
        let (conn_res, (local_env, _)) = tokio::join!(
            self.connect_lightweight_v3_aware_with_rpc(target),
            self.transport_hub.sample_fresh_local_net_env(false),
        );
        let (_peer, transport, rpc_hub) = conn_res?;
        let stats = transport.stats();
        let local_addrs = self.transport_hub.local_direct_addrs();
        let local_addr = nndesk_transport::stats::select_local_display_ip_for_remote(
            stats.path_kind,
            &local_addrs,
            stats.remote_addr.as_deref(),
        );
        let endpoints = self.collect_diagnostic_endpoints(target.relay_url.as_deref());
        let fallback_remote_env = rpc_hub
            .remote_capabilities_ext()
            .map(|ext| PeerNetEnvSnapshot {
                hw_encode: ext.hw_encode,
                capture_backend: ext.capture_backend,
                ..PeerNetEnvSnapshot::default()
            })
            .unwrap_or_default();

        Ok(execute_link_diagnosis_over_transport(TransportDiagInput {
            transport: transport.as_ref(),
            rpc_hub: &rpc_hub,
            local_env,
            fallback_remote_env,
            fallback_rtt_samples: &[],
            local_addr,
            endpoints: &endpoints,
            host_os_label: "远端电脑",
        })
        .await)
    }
}

impl MobileRemoteSession {
    /// 在活跃远控会话上执行无感双向探针诊断并拼装白话结论、直连规则与 AI 排障提示词。
    pub(crate) async fn diagnose_session_link_inner(
        &self,
    ) -> Result<MobileLinkDiagnosis, MobileError> {
        let transport = self
            .orchestrator
            .active_transport()
            .ok_or_else(|| MobileError::network("会话传输连接尚未就绪或已断开"))?;
        let snap = self.orchestrator.snapshot();
        let stats = transport.stats();
        let local_addrs = self.runtime.transport_hub.local_direct_addrs();
        let local_addr = nndesk_transport::stats::select_local_display_ip_for_remote(
            stats.path_kind,
            &local_addrs,
            stats.remote_addr.as_deref(),
        );
        let (local_env, _) = self
            .runtime
            .transport_hub
            .sample_fresh_local_net_env(false)
            .await;
        let relay_hint = self
            .mirror
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .connect_request
            .target
            .relay_url
            .clone();
        let endpoints = self
            .runtime
            .collect_diagnostic_endpoints(relay_hint.as_deref());
        let rtt_history: Vec<u32> = self
            .rtt_history_ms
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .copied()
            .collect();
        let ext = self
            .orchestrator
            .remote_capabilities_ext()
            .or_else(|| self.rpc_hub.remote_capabilities_ext());
        let missing_permissions = snap
            .remote_capabilities
            .map(|c| c.missing_permissions)
            .unwrap_or_default();
        let fallback_remote_env = PeerNetEnvSnapshot {
            hw_encode: ext.as_ref().is_some_and(|e| e.hw_encode),
            capture_backend: ext.map(|e| e.capture_backend).unwrap_or_default(),
            missing_permissions,
            ..PeerNetEnvSnapshot::default()
        };

        Ok(execute_link_diagnosis_over_transport(TransportDiagInput {
            transport: transport.as_ref(),
            rpc_hub: &self.rpc_hub,
            local_env,
            fallback_remote_env,
            fallback_rtt_samples: &rtt_history,
            local_addr,
            endpoints: &endpoints,
            host_os_label: format_device_os_label(snap.remote_os),
        })
        .await)
    }
}

pub(crate) fn format_device_os_label(os: Option<DeviceOs>) -> &'static str {
    match os {
        Some(DeviceOs::Windows) => "Windows",
        Some(DeviceOs::MacOs) => "macOS",
        Some(DeviceOs::Linux) => "Linux",
        _ => "桌面系统",
    }
}

fn now_unix_micros() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}
