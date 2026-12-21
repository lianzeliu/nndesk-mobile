//! 二轮深度审计（Wave 4：`#85` / `#87`）操控模式与 v3 存量向后兼容回归测试：
//! 1. `[P0-1]` `MobileInteractionMode::TouchScroll` 四态枚举与 `MobileExtraPrefs` `"touch_scroll"` 1:1 落盘往返；
//! 2. `[P0-2]` 严苛 v3 特性位门禁与存量 `<= v0.1.10` 旧版主机零崩溃兼容：
//!    - `validate_window_fit_access_and_capability` 与 `MobileHostCapabilities.supports_mobile_viewport_fit`；
//!    - `execute_link_diagnosis_over_transport` 在 `PeerCapabilitiesExt == None` 时零 `DiagProbeRequest` 发包；
//!    - `LightweightTransportPool::get_or_connect_v3_aware_via_endpoint` 对新版 `video_free` v3 主机按需协商扩展能力，
//!      对收到任何 v3 消息即断流的 `<= v0.1.10` 主机 1 RTT 锁定 `ConfirmedLegacyV1`、重连纯 v1 并成功返回 V1 应用列表。
//!
//! @author kongweiguang

use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Instant,
};

use nndesk_application::{
    AppError,
    ports::transport::{
        BulkStream, IncomingVideoFrame, PeerAddress, PeerConnectionStats, PeerTransport,
        RelayPolicy, TransportEndpoint,
    },
};
use nndesk_domain::{
    AccessMode, ChromaSubsampling, ColorDepth, DeviceOs, EndpointIdentity, NatTopologyKind,
    PeerNetEnvSnapshot, TransportPathKind, VideoCodecKind,
};
use nndesk_mobile_core::{
    MobileError, MobileHostCapabilities, MobileInteractionMode, MobileLinkPathMode,
    runtime::{
        control_rpc::{PeerProtocolTier, query_remote_apps_v2_over_transport},
        diagnostics::{TransportDiagInput, execute_link_diagnosis_over_transport},
        lightweight_pool::LightweightTransportPool,
    },
    security_adapter::MobileExtraPrefs,
    session::viewport_fit::validate_window_fit_access_and_capability,
};
use nndesk_protocol::{
    AppCatalogEntryV2, AuthMethod, BulkChannelKind, ControlMessage, DatagramPacket,
    DisplayDescriptor, FEAT_APPS_CATALOG_V2, FEAT_DIAG_PROBE, FEAT_MOBILE_VIEWPORT_FIT,
    HostPlatformCapabilities, InstalledAppDescriptor, PeerCapabilitiesExtInfo, StreamNegotiation,
    VideoFrameHeader, compute_auth_proof_digest,
};

#[test]
fn p0_1_touch_scroll_interaction_mode_roundtrips_without_degrading_to_direct_touch() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mut prefs = MobileExtraPrefs::default();
    assert_eq!(
        prefs.interaction_mode(),
        MobileInteractionMode::MousePointer
    );

    prefs.set_interaction_mode(MobileInteractionMode::TouchScroll);
    assert_eq!(prefs.default_interaction_mode, "touch_scroll");
    prefs.save(temp.path()).expect("save mobile prefs");

    let reloaded = MobileExtraPrefs::load(temp.path());
    assert_eq!(reloaded.default_interaction_mode, "touch_scroll");
    assert_eq!(
        reloaded.interaction_mode(),
        MobileInteractionMode::TouchScroll
    );
    assert_ne!(
        reloaded.interaction_mode(),
        MobileInteractionMode::DirectTouch
    );
}

#[test]
fn p0_2_viewport_fit_capability_gate_blocks_view_only_and_legacy_hosts() {
    assert!(!MobileHostCapabilities::default().supports_mobile_viewport_fit);
    assert!(
        !MobileHostCapabilities::from(&HostPlatformCapabilities::default())
            .supports_mobile_viewport_fit
    );

    let full_v3_ext = PeerCapabilitiesExtInfo {
        feature_bits: FEAT_MOBILE_VIEWPORT_FIT,
        hw_encode: true,
        capture_backend: "SCK".to_owned(),
    };
    assert!(matches!(
        validate_window_fit_access_and_capability(false, Some(&full_v3_ext)),
        Err(MobileError::PermissionDenied { .. })
    ));
    assert!(matches!(
        validate_window_fit_access_and_capability(true, None),
        Err(MobileError::Unsupported { .. })
    ));
    assert!(matches!(
        validate_window_fit_access_and_capability(
            true,
            Some(&PeerCapabilitiesExtInfo {
                feature_bits: FEAT_DIAG_PROBE,
                hw_encode: true,
                capture_backend: "DXGI".to_owned(),
            }),
        ),
        Err(MobileError::Unsupported { .. })
    ));
    validate_window_fit_access_and_capability(true, Some(&full_v3_ext))
        .expect("v3 host with viewport fit bit must pass");
}

#[derive(Clone, Copy)]
enum SimHostKind {
    StrictLegacyV0110,
    ModernV3VideoFree,
}

struct SimHostConnection {
    remote_id: EndpointIdentity,
    kind: SimHostKind,
    server_nonce: [u8; 32],
    expected_credential: Vec<u8>,
    closed: AtomicBool,
    inbound: tokio::sync::Mutex<VecDeque<Option<ControlMessage>>>,
    inbound_notify: tokio::sync::Notify,
    wire_log: Arc<Mutex<Vec<String>>>,
}

impl SimHostConnection {
    fn boxed(
        remote_id: EndpointIdentity,
        kind: SimHostKind,
        expected_credential: Vec<u8>,
        wire_log: Arc<Mutex<Vec<String>>>,
    ) -> Box<dyn PeerTransport> {
        let server_nonce = [9u8; 32];
        let mut q = VecDeque::new();
        q.push_back(Some(ControlMessage::AuthChallenge {
            nonce: server_nonce,
            methods: vec![AuthMethod::TemporaryPin],
        }));
        Box::new(Self {
            remote_id,
            kind,
            server_nonce,
            expected_credential,
            closed: AtomicBool::new(false),
            inbound: tokio::sync::Mutex::new(q),
            inbound_notify: tokio::sync::Notify::new(),
            wire_log,
        })
    }

    async fn push(&self, item: Option<ControlMessage>) {
        self.inbound.lock().await.push_back(item);
        self.inbound_notify.notify_waiters();
    }
}

#[async_trait::async_trait]
impl PeerTransport for SimHostConnection {
    fn remote_endpoint_id(&self) -> EndpointIdentity {
        self.remote_id.clone()
    }

    /// 模拟普通局域网连接，避免升级阶段干扰会话回归测试。
    fn stats(&self) -> PeerConnectionStats {
        PeerConnectionStats {
            path_kind: TransportPathKind::DirectLan,
            p2p_upgrade_phase: Default::default(),
            p2p_diagnostics: String::new(),
            rtt_ms: 5,
            packet_loss_pct: 0.0,
            tx_bitrate_kbps: 500,
            rx_bitrate_kbps: 12_000,
            remote_addr: Some("192.168.1.50:9900".to_owned()),
        }
    }

    async fn send_control(&self, message: &ControlMessage) -> Result<(), AppError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(AppError::Transport("stream closed".to_owned()));
        }
        match message {
            ControlMessage::AuthResponse(proof) => {
                let digest = compute_auth_proof_digest(
                    &self.server_nonce,
                    &proof.client_nonce,
                    &self.expected_credential,
                );
                self.push(Some(ControlMessage::AuthResult {
                    accepted: proof.proof_bytes == digest,
                    reason: None,
                    granted_mode: AccessMode::FullControl,
                }))
                .await;
            }
            ControlMessage::UpdateProfile(_) => {
                self.push(Some(ControlMessage::HostInfo {
                    host_os: DeviceOs::Windows,
                    host_name: "SimHost".to_owned(),
                    capabilities: HostPlatformCapabilities::default(),
                }))
                .await;
                self.push(Some(ControlMessage::DisplayTopology(vec![
                    DisplayDescriptor {
                        id: 0,
                        name: "Primary".to_owned(),
                        model_name: None,
                        width: 1920,
                        height: 1080,
                        refresh_hz: 60,
                        x: 0,
                        y: 0,
                        is_primary: true,
                        is_virtual: false,
                        scale_percent: 100,
                        dpi_scale_percent: 100,
                    },
                ])))
                .await;
                self.push(Some(ControlMessage::NegotiateStream(StreamNegotiation {
                    selected_codec: VideoCodecKind::Hevc,
                    chroma: ChromaSubsampling::Yuv420,
                    color_depth: ColorDepth::Bit8,
                    display_id: 0,
                    width: 1920,
                    height: 1080,
                    target_fps: 30,
                    initial_bitrate_kbps: 2_000,
                    audio_enabled: false,
                    true_opus_enabled: true,
                    adjustment_reasons: Vec::new(),
                })))
                .await;
            }
            ControlMessage::PeerCapabilitiesExt { .. }
            | ControlMessage::ListAppsCatalogV2
            | ControlMessage::DiagProbeRequest { .. }
            | ControlMessage::MobileViewportFitRequest { .. } => {
                let label = match message {
                    ControlMessage::PeerCapabilitiesExt { .. } => "PeerCapabilitiesExt",
                    ControlMessage::ListAppsCatalogV2 => "ListAppsCatalogV2",
                    ControlMessage::DiagProbeRequest { .. } => "DiagProbeRequest",
                    _ => "MobileViewportFitRequest",
                };
                self.wire_log.lock().unwrap().push(label.to_owned());
                match (self.kind, message) {
                    (SimHostKind::StrictLegacyV0110, _) => {
                        self.closed.store(true, Ordering::Release);
                        self.push(None).await;
                    }
                    (
                        SimHostKind::ModernV3VideoFree,
                        ControlMessage::PeerCapabilitiesExt { .. },
                    ) => {
                        self.push(Some(ControlMessage::PeerCapabilitiesExt {
                            feature_bits: FEAT_APPS_CATALOG_V2
                                | FEAT_DIAG_PROBE
                                | FEAT_MOBILE_VIEWPORT_FIT,
                            hw_encode: true,
                            capture_backend: "DXGI".to_owned(),
                        }))
                        .await;
                    }
                    (SimHostKind::ModernV3VideoFree, ControlMessage::ListAppsCatalogV2) => {
                        self.push(Some(ControlMessage::AppsCatalogV2 {
                            apps: vec![AppCatalogEntryV2 {
                                name: "飞书".to_owned(),
                                english_name: Some("Feishu".to_owned()),
                                executable_path: r"C:\Program Files\Feishu\Feishu.exe".to_owned(),
                                icon_key: Some("chat".to_owned()),
                                is_running: true,
                                window_titles: vec!["飞书会议".to_owned()],
                            }],
                        }))
                        .await;
                    }
                    _ => {}
                }
            }
            ControlMessage::ListInstalledApps => {
                self.wire_log
                    .lock()
                    .unwrap()
                    .push("ListInstalledApps".to_owned());
                self.push(Some(ControlMessage::InstalledAppsList {
                    apps: vec![InstalledAppDescriptor {
                        name: "LegacyCalc".to_owned(),
                        executable_path: r"C:\Windows\System32\calc.exe".to_owned(),
                        icon_key: None,
                    }],
                }))
                .await;
            }
            _ => {}
        }
        Ok(())
    }

    async fn recv_control(&self) -> Result<Option<ControlMessage>, AppError> {
        loop {
            let notified = self.inbound_notify.notified();
            if let Some(item) = self.inbound.lock().await.pop_front() {
                return Ok(item);
            }
            if self.closed.load(Ordering::Acquire) {
                return Ok(None);
            }
            notified.await;
        }
    }

    async fn send_datagram(&self, _packet: &DatagramPacket) -> Result<(), AppError> {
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
    async fn close(&self, _reason: &str, _deadline: Instant) -> Result<(), AppError> {
        self.closed.store(true, Ordering::Release);
        self.push(None).await;
        Ok(())
    }
}

struct SimHostEndpoint {
    local_id: EndpointIdentity,
    kind: SimHostKind,
    expected_credential: Vec<u8>,
    connect_calls: AtomicUsize,
    wire_log: Arc<Mutex<Vec<String>>>,
}

#[async_trait::async_trait]
impl TransportEndpoint for SimHostEndpoint {
    fn local_endpoint_id(&self) -> EndpointIdentity {
        self.local_id.clone()
    }

    async fn apply_relay_policy(&self, _policy: RelayPolicy) -> Result<(), AppError> {
        Ok(())
    }

    async fn connect(
        &self,
        target: PeerAddress,
        _deadline: Instant,
    ) -> Result<Box<dyn PeerTransport>, AppError> {
        self.connect_calls.fetch_add(1, Ordering::SeqCst);
        Ok(SimHostConnection::boxed(
            target.endpoint_id,
            self.kind,
            self.expected_credential.clone(),
            Arc::clone(&self.wire_log),
        ))
    }

    async fn accept(&self) -> Result<Box<dyn PeerTransport>, AppError> {
        Err(AppError::Transport("unused".to_owned()))
    }

    async fn shutdown(&self, _deadline: Instant) -> Result<(), AppError> {
        Ok(())
    }
}

#[tokio::test]
async fn p0_2_lightweight_v3_discovery_handles_strict_v0110_legacy_and_modern_video_free_hosts() {
    let handle = tokio::runtime::Handle::current();
    let pin = b"654321".to_vec();

    let legacy_peer = PeerAddress::from_endpoint(EndpointIdentity::parse("1".repeat(64)).unwrap());
    let legacy_ep = SimHostEndpoint {
        local_id: EndpointIdentity::parse("2".repeat(64)).unwrap(),
        kind: SimHostKind::StrictLegacyV0110,
        expected_credential: pin.clone(),
        connect_calls: AtomicUsize::new(0),
        wire_log: Arc::new(Mutex::new(Vec::new())),
    };
    let pool = LightweightTransportPool::new();
    let (tr1, hub1) = pool
        .get_or_connect_v3_aware_via_endpoint(
            &legacy_ep,
            &handle,
            legacy_peer.clone(),
            AuthMethod::TemporaryPin,
            pin.clone(),
            "TestPhone".to_owned(),
        )
        .await
        .expect("must recover with pure v1 connection");
    assert_eq!(
        pool.peer_tier(&legacy_peer.endpoint_id),
        PeerProtocolTier::ConfirmedLegacyV1
    );
    assert_eq!(legacy_ep.connect_calls.load(Ordering::SeqCst), 2);

    let apps = query_remote_apps_v2_over_transport(tr1.as_ref(), &hub1)
        .await
        .expect("v1 fallback must succeed on reconnected transport");
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].name, "LegacyCalc");
    assert_eq!(
        *legacy_ep.wire_log.lock().unwrap(),
        vec![
            "PeerCapabilitiesExt".to_owned(),
            "ListInstalledApps".to_owned()
        ]
    );

    pool.evict(&legacy_peer.endpoint_id).await;
    let (tr2, hub2) = pool
        .get_or_connect_v3_aware_via_endpoint(
            &legacy_ep,
            &handle,
            legacy_peer.clone(),
            AuthMethod::TemporaryPin,
            pin.clone(),
            "TestPhone".to_owned(),
        )
        .await
        .expect("cached tier must connect pure v1 directly");
    assert_eq!(legacy_ep.connect_calls.load(Ordering::SeqCst), 3);
    let diag = execute_link_diagnosis_over_transport(TransportDiagInput {
        transport: tr2.as_ref(),
        rpc_hub: &hub2,
        local_env: PeerNetEnvSnapshot {
            nat_kind: NatTopologyKind::Cone,
            ..PeerNetEnvSnapshot::default()
        },
        fallback_remote_env: PeerNetEnvSnapshot::default(),
        fallback_rtt_samples: &[6, 8, 7],
        local_addr: Some("192.168.1.12".to_owned()),
        endpoints: &[],
        host_os_label: "Windows",
    })
    .await;
    assert_eq!(diag.path_mode, MobileLinkPathMode::Lan);
    assert_eq!(diag.rtt_avg_ms, 7);
    assert!(
        !legacy_ep
            .wire_log
            .lock()
            .unwrap()
            .contains(&"DiagProbeRequest".to_owned())
    );

    let modern_peer = PeerAddress::from_endpoint(EndpointIdentity::parse("3".repeat(64)).unwrap());
    let modern_ep = SimHostEndpoint {
        local_id: EndpointIdentity::parse("2".repeat(64)).unwrap(),
        kind: SimHostKind::ModernV3VideoFree,
        expected_credential: pin.clone(),
        connect_calls: AtomicUsize::new(0),
        wire_log: Arc::new(Mutex::new(Vec::new())),
    };
    let (tr_v3, hub_v3) = pool
        .get_or_connect_v3_aware_via_endpoint(
            &modern_ep,
            &handle,
            modern_peer.clone(),
            AuthMethod::TemporaryPin,
            pin,
            "TestPhone".to_owned(),
        )
        .await
        .expect("modern v3 lightweight connect");
    assert_eq!(modern_ep.connect_calls.load(Ordering::SeqCst), 1);
    assert!(matches!(
        pool.peer_tier(&modern_peer.endpoint_id),
        PeerProtocolTier::ConfirmedV3(_)
    ));
    let v2_apps = query_remote_apps_v2_over_transport(tr_v3.as_ref(), &hub_v3)
        .await
        .expect("v2 catalog");
    assert_eq!(v2_apps.len(), 1);
    assert_eq!(v2_apps[0].name, "飞书");
    assert!(v2_apps[0].is_running);
}
