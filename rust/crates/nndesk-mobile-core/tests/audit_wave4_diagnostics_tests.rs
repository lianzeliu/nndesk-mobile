//! 二轮深度审计（Wave 4：`#85` / `#87`）`[P1-5]` 链路诊断回归测试：
//! 1. 单机诚实预检 `build_mobile_local_link_diagnosis`：消除未连接远端设备时虚假的“运营商大内网 / 被控端缺少公网 IPv6”与离线误报 `UdpBlocked`；
//! 2. 双步独立上下行 128 KiB 突发测速：准确反映非对称上/下行带宽瓶颈，消除虚假 `uplink_mbps == downlink_mbps`；
//! 3. `ControlRpcHub::diag_waiters` 超时自动回收，确保慢链路或丢包零表项泄漏。
//!
//! @author kongweiguang

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use nndesk_application::{
    AppError,
    ports::transport::{BulkStream, IncomingVideoFrame, PeerConnectionStats, PeerTransport},
};
use nndesk_domain::{EndpointIdentity, NatTopologyKind, PeerNetEnvSnapshot, TransportPathKind};
use nndesk_mobile_core::{
    MobileDiagHealthLevel, MobileLinkRootCause,
    runtime::{
        control_rpc::ControlRpcHub,
        diagnostics::{
            TransportDiagInput, build_mobile_local_link_diagnosis,
            execute_link_diagnosis_over_transport,
        },
    },
};
use nndesk_protocol::{
    AppCatalogEntryV2, BulkChannelKind, ControlMessage, DatagramPacket, FEAT_APPS_CATALOG_V2,
    FEAT_DIAG_PROBE, FEAT_MOBILE_VIEWPORT_FIT, InstalledAppDescriptor, PeerCapabilitiesExtInfo,
    VideoFrameHeader,
};

struct AsymmetricAndDropDiagTransport {
    remote_id: EndpointIdentity,
    rpc_hub: Arc<ControlRpcHub>,
    drop_all_probes: bool,
}

#[async_trait::async_trait]
impl PeerTransport for AsymmetricAndDropDiagTransport {
    fn remote_endpoint_id(&self) -> EndpointIdentity {
        self.remote_id.clone()
    }

    /// 固定未升级的广域网样本，使诊断结果仅反映模拟链路条件。
    fn stats(&self) -> PeerConnectionStats {
        PeerConnectionStats {
            path_kind: TransportPathKind::DirectWan,
            p2p_upgrade_phase: Default::default(),
            p2p_diagnostics: String::new(),
            rtt_ms: 10,
            packet_loss_pct: 0.0,
            tx_bitrate_kbps: 300,
            rx_bitrate_kbps: 9_000,
            remote_addr: Some("203.0.113.9:9900".to_owned()),
        }
    }

    async fn send_control(&self, message: &ControlMessage) -> Result<(), AppError> {
        if self.drop_all_probes {
            return Ok(());
        }
        if let ControlMessage::DiagProbeRequest {
            probe_id,
            client_send_us,
            echo_bytes,
            uplink_payload,
        } = message
        {
            let hub = Arc::clone(&self.rpc_hub);
            let pid = *probe_id;
            let ts = *client_send_us;
            let echo = *echo_bytes as usize;
            // 模拟典型家庭宽带/5G 非对称链路：纯上行 128 KiB 耗时 48ms，纯下行 128 KiB 耗时 6ms，微探针 2ms
            let delay_ms = if !uplink_payload.is_empty() && echo == 0 {
                48
            } else if uplink_payload.is_empty() && echo > 1024 {
                6
            } else {
                2
            };
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                hub.on_diag_probe_response(
                    pid,
                    ts,
                    PeerNetEnvSnapshot {
                        nat_kind: NatTopologyKind::Cone,
                        has_global_ipv6: true,
                        ..PeerNetEnvSnapshot::default()
                    },
                    echo,
                );
            });
        }
        Ok(())
    }

    async fn recv_control(&self) -> Result<Option<ControlMessage>, AppError> {
        Ok(None)
    }

    async fn send_datagram(&self, _p: &DatagramPacket) -> Result<(), AppError> {
        Ok(())
    }

    async fn recv_datagram(&self) -> Result<Option<DatagramPacket>, AppError> {
        Ok(None)
    }

    async fn send_video_frame(&self, _h: &VideoFrameHeader, _p: &[u8]) -> Result<(), AppError> {
        Ok(())
    }

    async fn recv_video_frame(&self) -> Result<Option<IncomingVideoFrame>, AppError> {
        Ok(None)
    }

    async fn open_bulk_stream(&self, _k: BulkChannelKind) -> Result<Box<dyn BulkStream>, AppError> {
        Err(AppError::Transport("unused".to_owned()))
    }

    async fn accept_bulk_stream(
        &self,
    ) -> Result<Option<(BulkChannelKind, Box<dyn BulkStream>)>, AppError> {
        Ok(None)
    }

    async fn close(&self, _r: &str, _d: Instant) -> Result<(), AppError> {
        Ok(())
    }
}

#[tokio::test]
async fn p1_5_local_honest_diagnosis_asymmetric_burst_and_waiter_cleanup() {
    // 1. 单机诚实预检：锥形 NAT（即便无 IPv6 且已连 Home Relay）亦不得误报“被控端缺少公网 IPv6”
    let cone_env = PeerNetEnvSnapshot {
        nat_kind: NatTopologyKind::Cone,
        has_global_ipv6: false,
        ..PeerNetEnvSnapshot::default()
    };
    let local_ok = build_mobile_local_link_diagnosis(
        &cone_env,
        true,
        Some("192.168.31.18".to_owned()),
        Some("https://relay.example.com".to_owned()),
        &["https://desk.example.com:8443".to_owned()],
        "Android",
    );
    assert_eq!(local_ok.level, MobileDiagHealthLevel::Good);
    assert_eq!(local_ok.cause, MobileLinkRootCause::DirectHealthy);
    assert_eq!(local_ok.remote_env.nat_label_zh, "未连接远端设备");
    assert!(!local_ok.detail.contains("被控端"));
    assert!(!local_ok.ai_agent_prompt.contains("被控端缺少公网 IPv6"));
    assert!(local_ok.ai_chat_prompt.contains("尚未连接远端被控设备"));

    // 离线/Fake-IP 导致 STUN 返回 Unknown 时：诚实提示待确认，绝不误报 UdpBlocked
    let unknown_env = PeerNetEnvSnapshot {
        nat_kind: NatTopologyKind::Unknown,
        ..PeerNetEnvSnapshot::default()
    };
    let local_unknown =
        build_mobile_local_link_diagnosis(&unknown_env, true, None, None, &[], "iOS");
    assert_eq!(local_unknown.level, MobileDiagHealthLevel::Warning);
    assert_ne!(local_unknown.cause, MobileLinkRootCause::UdpBlocked);
    assert_eq!(
        local_unknown.local_env.nat_label_zh,
        "未检出（离线或 DNS 受限）"
    );

    // 2. 双步非对称上下行突发测速：下行显著快于上行，消除虚假对称值
    let remote_id = EndpointIdentity::parse("5".repeat(64)).unwrap();
    let hub_asym = Arc::new(ControlRpcHub::new());
    hub_asym.on_peer_capabilities_ext(PeerCapabilitiesExtInfo {
        feature_bits: FEAT_DIAG_PROBE,
        hw_encode: true,
        capture_backend: "DXGI".to_owned(),
    });
    let tr_asym = AsymmetricAndDropDiagTransport {
        remote_id: remote_id.clone(),
        rpc_hub: Arc::clone(&hub_asym),
        drop_all_probes: false,
    };
    let diag_asym = execute_link_diagnosis_over_transport(TransportDiagInput {
        transport: &tr_asym,
        rpc_hub: &hub_asym,
        local_env: cone_env.clone(),
        fallback_remote_env: PeerNetEnvSnapshot::default(),
        fallback_rtt_samples: &[],
        local_addr: None,
        endpoints: &[],
        host_os_label: "Windows",
    })
    .await;
    assert!(
        diag_asym.downlink_mbps > diag_asym.uplink_mbps * 1.8,
        "expected asymmetric downlink ({}) >> uplink ({})",
        diag_asym.downlink_mbps,
        diag_asym.uplink_mbps
    );
    assert_eq!(hub_asym.pending_diag_waiter_count(), 0);

    // 3. 探针全部超时丢包时：ControlRpcHub::diag_waiters 必须 100% 清理归零
    let hub_drop = Arc::new(ControlRpcHub::new());
    hub_drop.on_peer_capabilities_ext(PeerCapabilitiesExtInfo {
        feature_bits: FEAT_DIAG_PROBE,
        hw_encode: false,
        capture_backend: String::new(),
    });
    let tr_drop = AsymmetricAndDropDiagTransport {
        remote_id,
        rpc_hub: Arc::clone(&hub_drop),
        drop_all_probes: true,
    };
    let _ = execute_link_diagnosis_over_transport(TransportDiagInput {
        transport: &tr_drop,
        rpc_hub: &hub_drop,
        local_env: cone_env,
        fallback_remote_env: PeerNetEnvSnapshot::default(),
        fallback_rtt_samples: &[12, 14],
        local_addr: None,
        endpoints: &[],
        host_os_label: "Windows",
    })
    .await;
    assert_eq!(hub_drop.pending_diag_waiter_count(), 0);
}

#[tokio::test]
async fn p1_reconnect_resets_control_rpc_hub_closed_latch_and_stale_peer_capabilities() {
    let hub = Arc::new(ControlRpcHub::new());
    hub.on_peer_capabilities_ext(PeerCapabilitiesExtInfo {
        feature_bits: FEAT_MOBILE_VIEWPORT_FIT | FEAT_APPS_CATALOG_V2,
        hw_encode: true,
        capture_backend: "DXGI".to_owned(),
    });
    hub.on_installed_apps(vec![InstalledAppDescriptor {
        name: "OldV1".to_owned(),
        executable_path: r"C:\old.exe".to_owned(),
        icon_key: None,
    }]);
    hub.on_apps_catalog_v2(vec![AppCatalogEntryV2 {
        name: "OldV2".to_owned(),
        english_name: None,
        executable_path: r"C:\old_v2.exe".to_owned(),
        icon_key: None,
        is_running: false,
        window_titles: Vec::new(),
    }]);
    let _dangling_waiter = hub.register_diag_probe_waiter(99);

    // 模拟断线自动重连或 HostServiceTakeover 阶段旧连接关闭
    hub.fail_all("host service takeover");
    assert!(hub.is_closed());

    // 验证 reset_for_reconnect 会立即排空并失败所有遗留的 apps / apps_v2 / launch 等待者，不跨代悬挂
    let apps_rx = hub.register_apps_waiter();
    let apps_v2_rx = hub.register_apps_v2_waiter();
    let launch_rx = hub.register_launch_waiter();
    hub.reset_for_reconnect();
    assert!(
        matches!(apps_rx.await, Ok(Err(_))),
        "apps waiter must fail fast on reset_for_reconnect"
    );
    assert!(
        matches!(apps_v2_rx.await, Ok(Err(_))),
        "apps_v2 waiter must fail fast on reset_for_reconnect"
    );
    assert!(
        matches!(launch_rx.await, Ok(Err(_))),
        "launch waiter must fail fast on reset_for_reconnect"
    );
    assert!(!hub.is_closed());
    assert!(hub.remote_capabilities_ext().is_none());
    assert!(hub.cached_apps().is_none());
    assert!(hub.cached_apps_v2().is_none());
    assert_eq!(hub.pending_diag_waiter_count(), 0);

    // 新连接控制泵随后推入 ServiceHost 的 PeerCapabilitiesExt 时，wait_peer_capabilities_ext 必须正常挂起等待并收到新值
    let hub_push = Arc::clone(&hub);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(15)).await;
        hub_push.on_peer_capabilities_ext(PeerCapabilitiesExtInfo {
            feature_bits: FEAT_DIAG_PROBE,
            hw_encode: false,
            capture_backend: "WGC".to_owned(),
        });
    });
    let fresh_ext = hub
        .wait_peer_capabilities_ext(Duration::from_millis(200))
        .await
        .expect("must await and receive fresh generation PeerCapabilitiesExt after reset");
    assert_eq!(fresh_ext.feature_bits, FEAT_DIAG_PROBE);
    assert!(!fresh_ext.supports(FEAT_MOBILE_VIEWPORT_FIT));
    assert_eq!(fresh_ext.capture_backend, "WGC");
}
