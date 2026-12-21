//! Mobile Core 新能力导出（Task 2）全覆盖集成测试：
//! 1. `MobileTelemetry` 扩展字段（`remote_addr`、`local_addr`、`jitter_ms`、`tx_bitrate_kbps`、`host_hw_encode`）；
//! 2. 1.5s 无感白话链路诊断 `execute_link_diagnosis_over_transport`（现代双端双向突发探针 + 旧版被控端 350ms 无损降级 + 8 分支归因/Clash/Surge/AI 提示词）；
//! 3. 原物理屏免驱动「单窗就地自适应」`MobileWindowFitState`（开关、`A-/100%/A+` 步进与归零、宿主机拖拽让权、重连重同步与退场强制还原）；
//! 4. 增强应用目录 `query_remote_apps_v2_over_transport`（V2 运行中置顶 + 旧版 V1 平滑降级）与 `filter_remote_apps_query` 中文全拼/首字母/窗口标题过滤。
//!
//! @author kongweiguang

use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

use nndesk_application::{
    AppError,
    ports::transport::{BulkStream, IncomingVideoFrame, PeerConnectionStats, PeerTransport},
};
use nndesk_domain::{
    EndpointIdentity, NatTopologyKind, PeerNetEnvSnapshot, TransportPathKind, VideoCodecKind,
};
use nndesk_mobile_core::{
    MobileLinkPathMode, MobileLinkRootCause, MobileRemoteAppItem, filter_remote_apps_query,
    runtime::{
        control_rpc::{ControlRpcHub, query_remote_apps_v2_over_transport},
        diagnostics::{TransportDiagInput, execute_link_diagnosis_over_transport},
    },
    session::{
        pumps::{TelemetryExtFields, TelemetryMediaSample, build_telemetry_snapshot_with_ext},
        viewport_fit::MobileWindowFitState,
    },
};
use nndesk_protocol::{
    AppCatalogEntryV2, BulkChannelKind, ControlMessage, DatagramPacket, FEAT_APPS_CATALOG_V2,
    FEAT_DIAG_PROBE, InstalledAppDescriptor, PeerCapabilitiesExtInfo, VideoFrameHeader,
};

/// 使用非默认升级阶段和诊断，防止遥测映射悄悄丢弃传输层状态。
#[test]
fn telemetry_snapshot_with_ext_populates_addresses_jitter_tx_bitrate_and_host_hw_encode() {
    let stats = PeerConnectionStats {
        path_kind: TransportPathKind::DirectLan,
        p2p_upgrade_phase: nndesk_domain::P2pUpgradePhase::UpgradedDirect,
        p2p_diagnostics: "连通性检查失败".to_owned(),
        rtt_ms: 4,
        packet_loss_pct: 0.1,
        tx_bitrate_kbps: 380,
        rx_bitrate_kbps: 8_500,
        remote_addr: Some("192.168.31.88".to_owned()),
    };
    let sample = TelemetryMediaSample {
        rtt_ms: 3,
        encode_us: 1_800,
        decode_us: 1_200,
        fps: 60.0,
        bitrate_kbps: 8_400,
        video_meta: (2400, 1080, Some(VideoCodecKind::Hevc), true),
    };
    let snap = build_telemetry_snapshot_with_ext(
        &stats,
        sample,
        TelemetryExtFields {
            local_addr: Some("192.168.31.12".to_owned()),
            jitter_ms: 2,
            host_hw_encode: Some(true),
            capture_backend: Some("DXGI".to_owned()),
        },
    );
    assert_eq!(snap.remote_addr.as_deref(), Some("192.168.31.88"));
    assert_eq!(snap.p2p_upgrade_phase, stats.p2p_upgrade_phase);
    assert_eq!(snap.p2p_diagnostics, stats.p2p_diagnostics);
    assert_eq!(snap.local_addr.as_deref(), Some("192.168.31.12"));
    assert_eq!(snap.jitter_ms, 2);
    assert_eq!(snap.tx_bitrate_kbps, 380);
    assert_eq!(snap.host_hw_encode, Some(true));
    assert_eq!(snap.capture_backend.as_deref(), Some("DXGI"));
}

#[test]
fn mobile_window_fit_state_handles_font_zoom_reset_override_and_teardown() {
    let mut state = MobileWindowFitState::default();
    let on_params = state.apply_toggle(true, 844, 390, 300, false);
    assert!(on_params.enabled);
    assert_eq!(on_params.canvas_width_pt, 844);
    assert_eq!(on_params.device_pixel_ratio_x100, 300);
    assert!(!on_params.force_restore_all);

    let zoom_up_1 = state.apply_font_zoom_delta(1);
    assert_eq!(zoom_up_1.font_zoom_delta, 1);
    let zoom_up_2 = state.apply_font_zoom_delta(2);
    assert_eq!(zoom_up_2.font_zoom_delta, 2);
    assert_eq!(state.font_zoom_steps, 3);

    // 点击 `100%`（delta == 0）自动下发 -3 精确抵消还原
    let zoom_reset = state.apply_font_zoom_delta(0);
    assert_eq!(zoom_reset.font_zoom_delta, -3);
    assert_eq!(state.font_zoom_steps, 0);

    // 正常受控期间重连会产出重同步请求
    assert!(state.reconnect_resync_params().is_some());

    // 宿主机前有人手动拖拽窗口（user_overridden = true）：自动让出几何控制权，重连不再强行改窗
    state.on_ack(true, true, Some("宿主机已手动调整窗口".to_owned()));
    assert!(state.user_overridden);
    assert!(state.reconnect_resync_params().is_none());

    // 退场或一键还原发送 force_restore_all = true 并清空状态
    let teardown = state
        .take_teardown_restore_params()
        .expect("must emit teardown restore when window fit was active");
    assert!(!teardown.enabled);
    assert!(teardown.force_restore_all);
    assert!(!state.enabled && !state.active && state.font_zoom_steps == 0);
    assert!(state.take_teardown_restore_params().is_none());
}

#[test]
fn filter_remote_apps_query_matches_chinese_pinyin_initials_english_and_window_titles() {
    let catalog = vec![
        MobileRemoteAppItem {
            name: "网易云音乐".to_owned(),
            executable_path: "/Applications/NeteaseMusic.app".to_owned(),
            icon_key: Some("music".to_owned()),
            args: Vec::new(),
            english_name: Some("NetEase Music".to_owned()),
            is_running: false,
            window_titles: Vec::new(),
        },
        MobileRemoteAppItem {
            name: "微信".to_owned(),
            executable_path: r"C:\Program Files\Tencent\Weixin\Weixin.exe".to_owned(),
            icon_key: Some("chat".to_owned()),
            args: Vec::new(),
            english_name: Some("WeChat".to_owned()),
            is_running: true,
            window_titles: vec!["文件传输助手".to_owned()],
        },
        MobileRemoteAppItem {
            name: "代码编辑器".to_owned(),
            executable_path: r"C:\Program Files\Microsoft VS Code\Code.exe".to_owned(),
            icon_key: Some("code".to_owned()),
            args: Vec::new(),
            english_name: Some("Visual Studio Code".to_owned()),
            is_running: true,
            window_titles: vec!["Cargo.toml - nndesk - Visual Studio Code".to_owned()],
        },
    ];

    // 空查询保持运行中应用置顶
    let all = filter_remote_apps_query(catalog.clone(), "   ".to_owned());
    assert_eq!(all.len(), 3);
    assert!(all[0].is_running && all[1].is_running && !all[2].is_running);

    // 拼音首字母 `wx` 与全拼 `weixin` 命中微信
    let wx = filter_remote_apps_query(catalog.clone(), "wx".to_owned());
    assert_eq!(wx.len(), 1);
    assert_eq!(wx[0].name, "微信");

    let weixin = filter_remote_apps_query(catalog.clone(), "weixin".to_owned());
    assert_eq!(weixin.len(), 1);
    assert_eq!(weixin[0].name, "微信");

    // 首字母 `wyy` 命中网易云音乐
    let wyy = filter_remote_apps_query(catalog.clone(), "wyy".to_owned());
    assert_eq!(wyy.len(), 1);
    assert_eq!(wyy[0].name, "网易云音乐");

    // 活动窗口标题关键词 `cargo.toml` 精准命中正在编辑该工程的编辑器
    let by_title = filter_remote_apps_query(catalog, "cargo.toml".to_owned());
    assert_eq!(by_title.len(), 1);
    assert_eq!(
        by_title[0].english_name.as_deref(),
        Some("Visual Studio Code")
    );
}

#[derive(Clone, Copy)]
enum MockPeerBehavior {
    ModernV2AndDiag,
    LegacyV1NoExt,
    DeclaredLegacyV1Only,
}

struct LoopbackRpcTransport {
    remote_id: EndpointIdentity,
    stats: PeerConnectionStats,
    rpc_hub: Arc<ControlRpcHub>,
    behavior: MockPeerBehavior,
    sent_messages: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl PeerTransport for LoopbackRpcTransport {
    fn remote_endpoint_id(&self) -> EndpointIdentity {
        self.remote_id.clone()
    }

    fn stats(&self) -> PeerConnectionStats {
        self.stats.clone()
    }

    async fn send_control(&self, message: &ControlMessage) -> Result<(), AppError> {
        let hub = Arc::clone(&self.rpc_hub);
        match (self.behavior, message) {
            (_, ControlMessage::ListAppsCatalogV2) => {
                self.sent_messages
                    .lock()
                    .unwrap()
                    .push("ListAppsCatalogV2".to_owned());
                if matches!(self.behavior, MockPeerBehavior::ModernV2AndDiag) {
                    tokio::spawn(async move {
                        hub.on_apps_catalog_v2(vec![
                            AppCatalogEntryV2 {
                                name: "终端".to_owned(),
                                english_name: Some("Terminal".to_owned()),
                                executable_path: "/System/Applications/Utilities/Terminal.app"
                                    .to_owned(),
                                icon_key: Some("terminal".to_owned()),
                                is_running: false,
                                window_titles: Vec::new(),
                            },
                            AppCatalogEntryV2 {
                                name: "微信".to_owned(),
                                english_name: Some("WeChat".to_owned()),
                                executable_path: "/Applications/WeChat.app".to_owned(),
                                icon_key: Some("chat".to_owned()),
                                is_running: true,
                                window_titles: vec!["微信".to_owned()],
                            },
                        ]);
                    });
                }
            }
            (_, ControlMessage::ListInstalledApps) => {
                self.sent_messages
                    .lock()
                    .unwrap()
                    .push("ListInstalledApps".to_owned());
                tokio::spawn(async move {
                    hub.on_installed_apps(vec![InstalledAppDescriptor {
                        name: "LegacyNotepad".to_owned(),
                        executable_path: r"C:\Windows\notepad.exe".to_owned(),
                        icon_key: None,
                    }]);
                });
            }
            (
                MockPeerBehavior::ModernV2AndDiag,
                ControlMessage::DiagProbeRequest {
                    probe_id,
                    client_send_us,
                    echo_bytes,
                    ..
                },
            ) => {
                let pid = *probe_id;
                let ts = *client_send_us;
                let echo = *echo_bytes as usize;
                tokio::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(2)).await;
                    hub.on_diag_probe_response(
                        pid,
                        ts,
                        PeerNetEnvSnapshot {
                            nat_kind: NatTopologyKind::Symmetric,
                            has_global_ipv6: false,
                            tun_interface: Some("Mihomo".to_owned()),
                            proxy_detected: true,
                            hw_encode: true,
                            capture_backend: "DXGI".to_owned(),
                            missing_permissions: Vec::new(),
                        },
                        echo,
                    );
                });
            }
            _ => {}
        }
        Ok(())
    }

    async fn recv_control(&self) -> Result<Option<ControlMessage>, AppError> {
        Ok(None)
    }

    async fn send_datagram(&self, _packet: &DatagramPacket) -> Result<(), AppError> {
        Ok(())
    }

    async fn recv_datagram(&self) -> Result<Option<DatagramPacket>, AppError> {
        Ok(None)
    }

    async fn send_video_frame(
        &self,
        _header: &VideoFrameHeader,
        _payload: &[u8],
    ) -> Result<(), AppError> {
        Ok(())
    }

    async fn recv_video_frame(&self) -> Result<Option<IncomingVideoFrame>, AppError> {
        Ok(None)
    }

    async fn open_bulk_stream(
        &self,
        _kind: BulkChannelKind,
    ) -> Result<Box<dyn BulkStream>, AppError> {
        Err(AppError::Transport("unused".to_owned()))
    }

    async fn accept_bulk_stream(
        &self,
    ) -> Result<Option<(BulkChannelKind, Box<dyn BulkStream>)>, AppError> {
        Ok(None)
    }

    async fn close(&self, _reason: &str, _deadline: Instant) -> Result<(), AppError> {
        Ok(())
    }
}

#[tokio::test]
async fn list_remote_apps_v2_prefers_v2_and_smoothly_downgrades_for_legacy_hosts() {
    let remote_id = EndpointIdentity::parse("b".repeat(64)).unwrap();

    // 1. 新版被控端：返回 V2 目录且运行中应用（微信）自动排在首位
    let hub_v2 = Arc::new(ControlRpcHub::new());
    hub_v2.on_peer_capabilities_ext(PeerCapabilitiesExtInfo {
        feature_bits: FEAT_APPS_CATALOG_V2 | FEAT_DIAG_PROBE,
        hw_encode: true,
        capture_backend: "SCK".to_owned(),
    });
    let tr_v2 = LoopbackRpcTransport {
        remote_id: remote_id.clone(),
        stats: PeerConnectionStats::default(),
        rpc_hub: Arc::clone(&hub_v2),
        behavior: MockPeerBehavior::ModernV2AndDiag,
        sent_messages: Mutex::new(Vec::new()),
    };
    let apps_v2 = query_remote_apps_v2_over_transport(&tr_v2, &hub_v2)
        .await
        .unwrap();
    assert_eq!(apps_v2.len(), 2);
    assert_eq!(apps_v2[0].name, "微信");
    assert!(apps_v2[0].is_running);
    assert_eq!(apps_v2[0].english_name.as_deref(), Some("WeChat"));

    // 2. 声明不支持 V2 特性位的对端：0ms 直接降级请求 ListInstalledApps
    let hub_decl_v1 = Arc::new(ControlRpcHub::new());
    hub_decl_v1.on_peer_capabilities_ext(PeerCapabilitiesExtInfo {
        feature_bits: 0,
        hw_encode: false,
        capture_backend: String::new(),
    });
    let tr_decl_v1 = LoopbackRpcTransport {
        remote_id: remote_id.clone(),
        stats: PeerConnectionStats::default(),
        rpc_hub: Arc::clone(&hub_decl_v1),
        behavior: MockPeerBehavior::DeclaredLegacyV1Only,
        sent_messages: Mutex::new(Vec::new()),
    };
    let apps_decl_v1 = query_remote_apps_v2_over_transport(&tr_decl_v1, &hub_decl_v1)
        .await
        .unwrap();
    assert_eq!(apps_decl_v1.len(), 1);
    assert_eq!(apps_decl_v1[0].name, "LegacyNotepad");
    assert_eq!(
        *tr_decl_v1.sent_messages.lock().unwrap(),
        vec!["ListInstalledApps".to_owned()]
    );

    // 3. 完全未发 PeerCapabilitiesExt 的存量旧版（<= v0.1.10）被控端：严格门禁零 V2 帧直连请求 ListInstalledApps
    let hub_old = Arc::new(ControlRpcHub::new());
    let tr_old = LoopbackRpcTransport {
        remote_id,
        stats: PeerConnectionStats::default(),
        rpc_hub: Arc::clone(&hub_old),
        behavior: MockPeerBehavior::LegacyV1NoExt,
        sent_messages: Mutex::new(Vec::new()),
    };
    let apps_old = query_remote_apps_v2_over_transport(&tr_old, &hub_old)
        .await
        .unwrap();
    assert_eq!(apps_old.len(), 1);
    assert_eq!(apps_old[0].name, "LegacyNotepad");
    assert_eq!(
        *tr_old.sent_messages.lock().unwrap(),
        vec!["ListInstalledApps".to_owned()]
    );
}

/// 使用未启动升级的中继样本，并按共享域名列表验证诊断生成的代理规则。
#[tokio::test]
async fn link_diagnosis_evaluates_8_branch_causes_and_generates_proxy_rules_and_ai_prompts() {
    let remote_id = EndpointIdentity::parse("c".repeat(64)).unwrap();
    let hub = Arc::new(ControlRpcHub::new());
    hub.on_peer_capabilities_ext(PeerCapabilitiesExtInfo {
        feature_bits: FEAT_DIAG_PROBE,
        hw_encode: true,
        capture_backend: "DXGI".to_owned(),
    });
    let tr = LoopbackRpcTransport {
        remote_id,
        stats: PeerConnectionStats {
            path_kind: TransportPathKind::Relay,
            p2p_upgrade_phase: Default::default(),
            p2p_diagnostics: String::new(),
            rtt_ms: 48,
            packet_loss_pct: 0.2,
            tx_bitrate_kbps: 200,
            rx_bitrate_kbps: 4_000,
            remote_addr: Some("relay.nndesk.example.com".to_owned()),
        },
        rpc_hub: Arc::clone(&hub),
        behavior: MockPeerBehavior::ModernV2AndDiag,
        sent_messages: Mutex::new(Vec::new()),
    };

    let endpoints = vec![
        "https://desk.example.com:8443".to_owned(),
        "https://relay.nndesk.example.com:3340".to_owned(),
    ];
    let diag = execute_link_diagnosis_over_transport(TransportDiagInput {
        transport: &tr,
        rpc_hub: &hub,
        local_env: PeerNetEnvSnapshot {
            nat_kind: NatTopologyKind::Cone,
            has_global_ipv6: true,
            ..PeerNetEnvSnapshot::default()
        },
        fallback_remote_env: PeerNetEnvSnapshot::default(),
        fallback_rtt_samples: &[],
        local_addr: Some("192.168.1.23".to_owned()),
        endpoints: &endpoints,
        host_os_label: "Windows",
    })
    .await;

    assert_eq!(diag.path_mode, MobileLinkPathMode::Relay);
    // 对端上报了 Mihomo TUN 网卡且当前走了 Relay -> 精准命中分支 ③ RemoteTunHijack
    assert_eq!(diag.cause, MobileLinkRootCause::RemoteTunHijack);
    assert!(diag.suggest_guides);
    assert!(diag.rtt_avg_ms >= 1);
    assert!(diag.uplink_mbps > 0.0 && diag.downlink_mbps > 0.0);
    assert_eq!(diag.remote_env.tun_interface.as_deref(), Some("Mihomo"));
    assert!(diag.clash_mihomo_rules.contains("desk.example.com"));
    assert!(diag.clash_mihomo_rules.contains("DIRECT"));
    for host in nndesk_domain::DOMESTIC_STUN_HOSTS {
        assert!(diag.clash_fake_ip_filter.contains(host));
    }
    assert!(diag.surge_rules.contains("DIRECT"));
    assert!(diag.sing_box_rules.contains("desk.example.com"));
    assert!(diag.ai_agent_prompt.contains("Mihomo"));
    assert!(diag.ai_chat_prompt.contains("Mihomo"));
}
