//! `LightweightTransportPool` 按 `endpoint_id` 异步单飞建连合并（零 `"replaced"` 自毁）
//! 与高版本未知 `ControlMessage` 跳过容错回归测试。
//!
//! @author kongweiguang

use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use nndesk_application::{
    AppError,
    ports::transport::{
        BulkStream, IncomingVideoFrame, PeerAddress, PeerConnectionStats, PeerTransport,
        RelayPolicy, TransportEndpoint,
    },
};
use nndesk_domain::{
    AccessMode, ChromaSubsampling, ColorDepth, DeviceOs, EndpointIdentity, VideoCodecKind,
};
use nndesk_mobile_core::runtime::lightweight_pool::{
    LightweightTransportPool, is_skippable_unknown_control_error,
};
use nndesk_protocol::{
    AuthMethod, BulkChannelKind, ControlMessage, DatagramPacket, DisplayDescriptor,
    FEAT_MOBILE_VIEWPORT_FIT, HostPlatformCapabilities, ProtocolError, StreamNegotiation,
    VideoFrameHeader, compute_auth_proof_digest,
};

enum ScriptedInbound {
    Msg(ControlMessage),
    Err(AppError),
}

struct MockLightweightTransport {
    remote_id: EndpointIdentity,
    server_nonce: [u8; 32],
    expected_credential: Vec<u8>,
    inbound: tokio::sync::Mutex<VecDeque<ScriptedInbound>>,
    inbound_notify: tokio::sync::Notify,
    closed_reasons: Mutex<Vec<String>>,
}

impl MockLightweightTransport {
    fn new(remote_id: EndpointIdentity, expected_credential: Vec<u8>) -> Arc<Self> {
        let server_nonce = [7u8; 32];
        let mut q = VecDeque::new();
        q.push_back(ScriptedInbound::Msg(ControlMessage::AuthChallenge {
            nonce: server_nonce,
            methods: vec![AuthMethod::TemporaryPin],
        }));
        Arc::new(Self {
            remote_id,
            server_nonce,
            expected_credential,
            inbound: tokio::sync::Mutex::new(q),
            inbound_notify: tokio::sync::Notify::new(),
            closed_reasons: Mutex::new(Vec::new()),
        })
    }

    async fn push_inbound(&self, item: ScriptedInbound) {
        self.inbound.lock().await.push_back(item);
        self.inbound_notify.notify_waiters();
    }
}

#[async_trait::async_trait]
impl PeerTransport for MockLightweightTransport {
    fn remote_endpoint_id(&self) -> EndpointIdentity {
        self.remote_id.clone()
    }

    fn stats(&self) -> PeerConnectionStats {
        PeerConnectionStats::default()
    }

    async fn send_control(&self, message: &ControlMessage) -> Result<(), AppError> {
        match message {
            ControlMessage::AuthResponse(proof) => {
                let expected = compute_auth_proof_digest(
                    &self.server_nonce,
                    &proof.client_nonce,
                    &self.expected_credential,
                );
                let accepted = proof.proof_bytes == expected;
                self.push_inbound(ScriptedInbound::Msg(ControlMessage::AuthResult {
                    accepted,
                    reason: None,
                    granted_mode: AccessMode::FullControl,
                }))
                .await;
            }
            ControlMessage::UpdateProfile(_) => {
                self.push_inbound(ScriptedInbound::Msg(ControlMessage::HostInfo {
                    host_os: DeviceOs::Windows,
                    host_name: "MockHost".to_owned(),
                    capabilities: HostPlatformCapabilities::default(),
                }))
                .await;
                self.push_inbound(ScriptedInbound::Msg(ControlMessage::DisplayTopology(vec![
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
                self.push_inbound(ScriptedInbound::Msg(ControlMessage::NegotiateStream(
                    StreamNegotiation {
                        selected_codec: VideoCodecKind::H264,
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
                    },
                )))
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
                return match item {
                    ScriptedInbound::Msg(m) => Ok(Some(m)),
                    ScriptedInbound::Err(e) => Err(e),
                };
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
        Err(AppError::Transport("unused in test".to_owned()))
    }

    async fn accept_bulk_stream(
        &self,
    ) -> Result<Option<(BulkChannelKind, Box<dyn BulkStream>)>, AppError> {
        Ok(None)
    }

    async fn close(&self, reason: &str, _deadline: Instant) -> Result<(), AppError> {
        self.closed_reasons.lock().unwrap().push(reason.to_owned());
        Ok(())
    }
}

struct SharedArcTransport(Arc<MockLightweightTransport>);

#[async_trait::async_trait]
impl PeerTransport for SharedArcTransport {
    fn remote_endpoint_id(&self) -> EndpointIdentity {
        self.0.remote_endpoint_id()
    }
    fn stats(&self) -> PeerConnectionStats {
        self.0.stats()
    }
    async fn send_control(&self, message: &ControlMessage) -> Result<(), AppError> {
        self.0.send_control(message).await
    }
    async fn recv_control(&self) -> Result<Option<ControlMessage>, AppError> {
        self.0.recv_control().await
    }
    async fn send_datagram(&self, packet: &DatagramPacket) -> Result<(), AppError> {
        self.0.send_datagram(packet).await
    }
    async fn recv_datagram(&self) -> Result<Option<DatagramPacket>, AppError> {
        self.0.recv_datagram().await
    }
    async fn send_video_frame(
        &self,
        header: &VideoFrameHeader,
        payload: &[u8],
    ) -> Result<(), AppError> {
        self.0.send_video_frame(header, payload).await
    }
    async fn recv_video_frame(&self) -> Result<Option<IncomingVideoFrame>, AppError> {
        self.0.recv_video_frame().await
    }
    async fn open_bulk_stream(
        &self,
        kind: BulkChannelKind,
    ) -> Result<Box<dyn BulkStream>, AppError> {
        self.0.open_bulk_stream(kind).await
    }
    async fn accept_bulk_stream(
        &self,
    ) -> Result<Option<(BulkChannelKind, Box<dyn BulkStream>)>, AppError> {
        self.0.accept_bulk_stream().await
    }
    async fn close(&self, reason: &str, deadline: Instant) -> Result<(), AppError> {
        self.0.close(reason, deadline).await
    }
}

struct CountingMockEndpoint {
    local_id: EndpointIdentity,
    connect_calls: AtomicUsize,
    created_transports: Mutex<Vec<Arc<MockLightweightTransport>>>,
}

impl CountingMockEndpoint {
    fn new() -> Self {
        Self {
            local_id: EndpointIdentity::parse("1".repeat(64)).unwrap(),
            connect_calls: AtomicUsize::new(0),
            created_transports: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait::async_trait]
impl TransportEndpoint for CountingMockEndpoint {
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
        tokio::time::sleep(Duration::from_millis(40)).await;
        let mock = MockLightweightTransport::new(target.endpoint_id, b"123456".to_vec());
        self.created_transports
            .lock()
            .unwrap()
            .push(Arc::clone(&mock));
        Ok(Box::new(SharedArcTransport(mock)))
    }

    async fn accept(&self) -> Result<Box<dyn PeerTransport>, AppError> {
        Err(AppError::PermissionDenied("viewer only".to_owned()))
    }

    async fn shutdown(&self, _deadline: Instant) -> Result<(), AppError> {
        Ok(())
    }
}

#[tokio::test]
async fn lightweight_pool_coalesces_concurrent_connects_and_skips_unknown_control_variants() {
    assert!(is_skippable_unknown_control_error(&AppError::Protocol(
        ProtocolError::Codec("Hit an enum we don't know how to deserialize".to_owned())
    )));
    assert!(is_skippable_unknown_control_error(&AppError::Protocol(
        ProtocolError::Codec("Serde Deserialization Error".to_owned())
    )));
    assert!(!is_skippable_unknown_control_error(&AppError::Transport(
        "stream eof".to_owned()
    )));
    assert!(!is_skippable_unknown_control_error(&AppError::Protocol(
        ProtocolError::PayloadTooLarge {
            max: 1024,
            actual: 2048,
        }
    )));

    let pool = Arc::new(LightweightTransportPool::new());
    let endpoint = Arc::new(CountingMockEndpoint::new());
    let peer_id = EndpointIdentity::parse("a".repeat(64)).unwrap();
    let target = PeerAddress::from_endpoint(peer_id.clone());
    let handle = tokio::runtime::Handle::current();

    let mut tasks = Vec::new();
    for _ in 0..8 {
        let p = Arc::clone(&pool);
        let ep = Arc::clone(&endpoint);
        let h = handle.clone();
        let t = target.clone();
        tasks.push(tokio::spawn(async move {
            p.get_or_connect_via_endpoint(
                ep.as_ref(),
                &h,
                t,
                AuthMethod::TemporaryPin,
                b"123456".to_vec(),
                "MobileTest".to_owned(),
            )
            .await
            .unwrap()
        }));
    }

    let mut first_transport = None;
    let mut first_rpc = None;
    for task in tasks {
        let (tr, rpc) = task.await.unwrap();
        if let Some(prev) = &first_transport {
            assert!(
                Arc::ptr_eq(prev, &tr),
                "all concurrent callers must share the exact same singleflight PeerTransport"
            );
        } else {
            first_transport = Some(tr);
            first_rpc = Some(rpc);
        }
    }

    assert_eq!(endpoint.connect_calls.load(Ordering::SeqCst), 1);
    let created = endpoint.created_transports.lock().unwrap().clone();
    assert_eq!(created.len(), 1);
    assert!(
        created[0].closed_reasons.lock().unwrap().is_empty(),
        "singleflight connect must never close('replaced') an in-flight peer connection"
    );

    let _tr = first_transport.unwrap();
    let rpc = first_rpc.unwrap();
    // 先注入一条高版本未知枚举变体错误，再下发真实 PeerCapabilitiesExt：
    // 接收泵必须跳过未知帧不断连，并把扩展能力写入 rpc_hub。
    created[0]
        .push_inbound(ScriptedInbound::Err(AppError::Protocol(
            ProtocolError::Codec("Serde Deserialization Error".to_owned()),
        )))
        .await;
    created[0]
        .push_inbound(ScriptedInbound::Msg(ControlMessage::PeerCapabilitiesExt {
            feature_bits: FEAT_MOBILE_VIEWPORT_FIT,
            hw_encode: true,
            capture_backend: "DXGI".to_owned(),
        }))
        .await;
    let ext = rpc
        .wait_peer_capabilities_ext(Duration::from_secs(2))
        .await
        .expect("unknown ControlMessage must be skipped without breaking control pump");
    assert!(ext.supports(FEAT_MOBILE_VIEWPORT_FIT));
    assert!(pool.contains_active(&peer_id));

    pool.clear_all().await;
    assert!(!pool.contains_active(&peer_id));
}
