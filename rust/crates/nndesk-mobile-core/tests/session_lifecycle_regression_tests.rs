//! 移动端远控会话生命周期闭环专项回归测试：
//! 1. 验证远端主动发送 `ControlMessage::SessionClosing { reason }`（如 Windows 锁屏 `0x80070005`）时，
//!    会话必须保留 `last_error = Some(reason)`、迁移至 `MobileSessionPhase::Failed` 并回调 `on_session_error`，
//!    绝不静默降级为 `Closed(last_error = None)`；
//! 2. 验证远端先发送 `SystemControlAck { action: HostServiceTakeover, accepted: true }` 再关闭旧连接时，
//!    移动端进入无红框 `Reconnecting` 自动重连至新服务宿主并恢复 `Streaming`，不误报 `on_session_error`；
//! 3. 验证 `request_input_elevation()` 正确发送 `ControlMessage::RequestInputElevation`。
//!
//! @author kongweiguang

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use nndesk_application::ports::transport::{PeerTransport, TransportEndpoint};
use nndesk_domain::{AccessMode, ChromaSubsampling, ColorDepth, DeviceOs, VideoCodecKind};
use nndesk_mobile_core::{
    MobileAuthKind, MobileConnectRequest, MobileCoreRuntime, MobileCursorSnapshot,
    MobileInteractionMode, MobileMasterKeyProvider, MobileQualityPreset, MobileRuntimeConfig,
    MobileSessionListener, MobileSessionPhase, MobileSessionSnapshot,
    session::lifecycle::{SERVICE_TAKEOVER_PENDING_TTL, is_service_takeover_deadline_active},
};
use nndesk_protocol::{
    AuthMethod, ControlMessage, DisplayDescriptor, HostPlatformCapabilities, StreamNegotiation,
    SystemControlKind,
};
use nndesk_transport::{EndpointConfig, IrohTransportEndpoint, build_share_ticket};
use tempfile::tempdir;

#[derive(Default)]
struct SessionTestKeychain {
    key: Mutex<Option<Vec<u8>>>,
}

impl MobileMasterKeyProvider for SessionTestKeychain {
    fn load_master_key(&self) -> Option<Vec<u8>> {
        self.key.lock().unwrap().clone()
    }

    fn store_master_key(&self, key: Vec<u8>) {
        *self.key.lock().unwrap() = Some(key);
    }

    fn delete_master_key(&self) {
        *self.key.lock().unwrap() = None;
    }
}

#[derive(Default)]
struct RecordingSessionListener {
    snapshots: Mutex<Vec<MobileSessionSnapshot>>,
    errors: Mutex<Vec<String>>,
    acks: Mutex<Vec<(String, bool, Option<String>)>>,
}

impl MobileSessionListener for RecordingSessionListener {
    fn on_session_snapshot_changed(&self, snapshot: MobileSessionSnapshot) {
        self.snapshots.lock().unwrap().push(snapshot);
    }

    fn on_video_size_changed(&self, _display_id: i32, _width: i32, _height: i32) {}

    fn on_cursor_updated(&self, _cursor: MobileCursorSnapshot) {}

    fn on_remote_clipboard_text(&self, _text: String) {}

    fn on_system_control_ack(&self, action: String, accepted: bool, detail: Option<String>) {
        self.acks.lock().unwrap().push((action, accepted, detail));
    }

    fn on_session_error(&self, message: String) {
        self.errors.lock().unwrap().push(message);
    }
}

#[test]
fn remote_session_closing_preserves_reason_and_transitions_to_failed() {
    let dir = tempdir().expect("tempdir");
    let rt = MobileCoreRuntime::create(
        MobileRuntimeConfig {
            files_dir: dir.path().join("files").to_string_lossy().into_owned(),
            cache_dir: dir.path().join("cache").to_string_lossy().into_owned(),
            device_name: "iPhone LockTest".to_owned(),
            client_os: Some("ios".to_owned()),
        },
        Arc::new(SessionTestKeychain::default()),
    )
    .expect("create runtime");

    let expected_reason = "DXGI 采集权限不足 (0x80070005)：远端已进入锁屏安全桌面".to_owned();
    let reason_for_host = expected_reason.clone();

    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let host_rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        host_rt.block_on(async move {
            let mut cfg = EndpointConfig::loopback();
            cfg.bind_loopback_only = true;
            let host_ep = Arc::new(IrohTransportEndpoint::bind(cfg).await.unwrap());
            let mut addr = host_ep.local_peer_address().unwrap();
            if addr.direct_addrs.is_empty() {
                let bound = host_ep.current_endpoint().unwrap().bound_sockets();
                addr.direct_addrs = bound.into_iter().map(|s| s.to_string()).collect();
            }
            let ticket =
                build_share_ticket(addr, Some("Win11-Lock".to_owned()), Some(DeviceOs::Windows))
                    .unwrap();
            ready_tx.send(ticket).unwrap();

            if let Ok(Ok(peer_box)) =
                tokio::time::timeout(Duration::from_secs(10), host_ep.accept()).await
            {
                let peer: Arc<dyn PeerTransport> = Arc::from(peer_box);
                complete_handshake(peer.as_ref()).await;
                tokio::time::sleep(Duration::from_millis(60)).await;
                let _ = peer
                    .send_control(&ControlMessage::SessionClosing {
                        reason: reason_for_host,
                    })
                    .await;
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        });
    });

    let ticket = ready_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    let listener = Arc::new(RecordingSessionListener::default());
    let req = MobileConnectRequest {
        ticket_or_endpoint: ticket,
        device_id: None,
        direct_addrs: Vec::new(),
        relay_url: None,
        auth_kind: MobileAuthKind::TrustedPeer,
        credential: String::new(),
        initial_interaction_mode: MobileInteractionMode::MousePointer,
        quality_preset: MobileQualityPreset::Auto,
        target_fps: 60,
        audio_enabled: false,
        max_screen_fps: 60,
    };

    block_on_current_thread(async {
        let session = Arc::clone(&rt)
            .connect_session(req, listener.clone())
            .await
            .expect("connect session");

        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            let snap = session.snapshot();
            if snap.phase == MobileSessionPhase::Failed {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }

        let final_snap = session.snapshot();
        assert_eq!(
            final_snap.phase,
            MobileSessionPhase::Failed,
            "remote SessionClosing must transition to Failed, never silently Closed"
        );
        assert_eq!(
            final_snap.last_error.as_deref(),
            Some(expected_reason.as_str())
        );

        let errors = listener.errors.lock().unwrap().clone();
        assert!(
            errors.iter().any(|e| e == &expected_reason),
            "on_session_error must be invoked with exact remote reason, got {errors:?}"
        );
    });
}

#[test]
fn host_service_takeover_and_request_input_elevation_auto_reconnect_cleanly() {
    let dir = tempdir().expect("tempdir");
    let rt = MobileCoreRuntime::create(
        MobileRuntimeConfig {
            files_dir: dir.path().join("files").to_string_lossy().into_owned(),
            cache_dir: dir.path().join("cache").to_string_lossy().into_owned(),
            device_name: "iPhone TakeoverTest".to_owned(),
            client_os: Some("ios".to_owned()),
        },
        Arc::new(SessionTestKeychain::default()),
    )
    .expect("create runtime");

    let saw_elevation_req = Arc::new(AtomicBool::new(false));
    let saw_elevation_host = Arc::clone(&saw_elevation_req);
    let accepted_count = Arc::new(AtomicUsize::new(0));
    let accepted_host = Arc::clone(&accepted_count);

    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let host_rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        host_rt.block_on(async move {
            let mut cfg = EndpointConfig::loopback();
            cfg.bind_loopback_only = true;
            let host_ep = Arc::new(IrohTransportEndpoint::bind(cfg).await.unwrap());
            let mut addr = host_ep.local_peer_address().unwrap();
            if addr.direct_addrs.is_empty() {
                let bound = host_ep.current_endpoint().unwrap().bound_sockets();
                addr.direct_addrs = bound.into_iter().map(|s| s.to_string()).collect();
            }
            let ticket = build_share_ticket(
                addr,
                Some("Win11-Takeover".to_owned()),
                Some(DeviceOs::Windows),
            )
            .unwrap();
            ready_tx.send(ticket).unwrap();

            // 第一次连接：收到 RequestInputElevation 后发 HostServiceTakeover + SessionClosing 模拟旧桌面进程移交服务
            if let Ok(Ok(peer_box)) =
                tokio::time::timeout(Duration::from_secs(10), host_ep.accept()).await
            {
                let peer: Arc<dyn PeerTransport> = Arc::from(peer_box);
                complete_handshake(peer.as_ref()).await;
                accepted_host.fetch_add(1, Ordering::SeqCst);
                while let Ok(Some(msg)) = peer.recv_control().await {
                    if matches!(msg, ControlMessage::RequestInputElevation) {
                        saw_elevation_host.store(true, Ordering::SeqCst);
                        let _ = peer
                            .send_control(&ControlMessage::SystemControlAck {
                                action: SystemControlKind::HostServiceTakeover,
                                accepted: true,
                                detail: Some("系统服务已就绪，正在自动切换并重连".to_owned()),
                            })
                            .await;
                        let _ = peer
                            .send_control(&ControlMessage::SessionClosing {
                                reason: "移交至后台高权限系统服务".to_owned(),
                            })
                            .await;
                        break;
                    }
                }
            }

            // 第二次连接：模拟高权限系统服务接管成功并保持在线
            if let Ok(Ok(peer_box)) =
                tokio::time::timeout(Duration::from_secs(10), host_ep.accept()).await
            {
                let peer: Arc<dyn PeerTransport> = Arc::from(peer_box);
                complete_handshake(peer.as_ref()).await;
                accepted_host.fetch_add(1, Ordering::SeqCst);
                while let Ok(Some(msg)) = peer.recv_control().await {
                    if let ControlMessage::Ping { seq, client_ts_us } = msg {
                        let _ = peer
                            .send_control(&ControlMessage::Pong {
                                seq,
                                client_ts_us,
                                host_rx_us: client_ts_us,
                            })
                            .await;
                    }
                }
            }
        });
    });

    let ticket = ready_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    let listener = Arc::new(RecordingSessionListener::default());
    let req = MobileConnectRequest {
        ticket_or_endpoint: ticket,
        device_id: None,
        direct_addrs: Vec::new(),
        relay_url: None,
        auth_kind: MobileAuthKind::TrustedPeer,
        credential: String::new(),
        initial_interaction_mode: MobileInteractionMode::MousePointer,
        quality_preset: MobileQualityPreset::Auto,
        target_fps: 60,
        audio_enabled: false,
        max_screen_fps: 60,
    };

    block_on_current_thread(async {
        let session = Arc::clone(&rt)
            .connect_session(req, listener.clone())
            .await
            .expect("connect session");

        Arc::clone(&session)
            .request_input_elevation()
            .await
            .expect("send RequestInputElevation");

        let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
        while tokio::time::Instant::now() < deadline {
            if accepted_count.load(Ordering::SeqCst) >= 2
                && session.snapshot().phase == MobileSessionPhase::Streaming
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }

        assert!(saw_elevation_req.load(Ordering::SeqCst));
        assert_eq!(accepted_count.load(Ordering::SeqCst), 2);
        assert_eq!(session.snapshot().phase, MobileSessionPhase::Streaming);
        assert!(
            listener.errors.lock().unwrap().is_empty(),
            "HostServiceTakeover auto-reconnect must not emit false session errors"
        );
        assert!(
            listener
                .acks
                .lock()
                .unwrap()
                .iter()
                .any(|(action, accepted, _)| action == "HostServiceTakeover" && *accepted)
        );

        Arc::clone(&session)
            .disconnect("test complete".to_owned())
            .await
            .expect("clean disconnect");
    });
}

#[test]
fn service_takeover_pending_deadline_expires_after_15s_ttl() {
    assert_eq!(SERVICE_TAKEOVER_PENDING_TTL, Duration::from_secs(15));
    let armed_at = Instant::now();
    let deadline = Some(armed_at + SERVICE_TAKEOVER_PENDING_TTL);

    assert!(!is_service_takeover_deadline_active(None, armed_at));
    assert!(is_service_takeover_deadline_active(deadline, armed_at));
    assert!(is_service_takeover_deadline_active(
        deadline,
        armed_at + SERVICE_TAKEOVER_PENDING_TTL
    ));
    assert!(
        !is_service_takeover_deadline_active(
            deadline,
            armed_at + SERVICE_TAKEOVER_PENDING_TTL + Duration::from_millis(1)
        ),
        "unfulfilled HostServiceTakeover notice must expire after 15s TTL"
    );
}

#[test]
fn network_switch_burst_auto_reconnects_without_session_error() {
    let dir = tempdir().expect("tempdir");
    let rt = MobileCoreRuntime::create(
        MobileRuntimeConfig {
            files_dir: dir.path().join("files").to_string_lossy().into_owned(),
            cache_dir: dir.path().join("cache").to_string_lossy().into_owned(),
            device_name: "Android NetSwitchTest".to_owned(),
            client_os: Some("android".to_owned()),
        },
        Arc::new(SessionTestKeychain::default()),
    )
    .expect("create runtime");

    let accepted_count = Arc::new(AtomicUsize::new(0));
    let accepted_host = Arc::clone(&accepted_count);

    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let host_rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        host_rt.block_on(async move {
            let mut cfg = EndpointConfig::loopback();
            cfg.bind_loopback_only = true;
            let host_ep = Arc::new(IrohTransportEndpoint::bind(cfg).await.unwrap());
            let mut addr = host_ep.local_peer_address().unwrap();
            if addr.direct_addrs.is_empty() {
                let bound = host_ep.current_endpoint().unwrap().bound_sockets();
                addr.direct_addrs = bound.into_iter().map(|s| s.to_string()).collect();
            }
            let ticket = build_share_ticket(
                addr,
                Some("Win11-NetSwitch".to_owned()),
                Some(DeviceOs::Windows),
            )
            .unwrap();
            ready_tx.send(ticket).unwrap();

            // 接受首次连接以及切网单飞重绑后的重连，保持每条连接在线响应 Ping。
            for _ in 0..4 {
                let Ok(Ok(peer_box)) =
                    tokio::time::timeout(Duration::from_secs(12), host_ep.accept()).await
                else {
                    break;
                };
                let accepted_inner = Arc::clone(&accepted_host);
                tokio::spawn(async move {
                    let peer: Arc<dyn PeerTransport> = Arc::from(peer_box);
                    complete_handshake(peer.as_ref()).await;
                    accepted_inner.fetch_add(1, Ordering::SeqCst);
                    while let Ok(Some(msg)) = peer.recv_control().await {
                        if let ControlMessage::Ping { seq, client_ts_us } = msg {
                            let _ = peer
                                .send_control(&ControlMessage::Pong {
                                    seq,
                                    client_ts_us,
                                    host_rx_us: client_ts_us,
                                })
                                .await;
                        }
                    }
                });
            }
        });
    });

    let ticket = ready_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    let listener = Arc::new(RecordingSessionListener::default());
    let req = MobileConnectRequest {
        ticket_or_endpoint: ticket,
        device_id: None,
        direct_addrs: Vec::new(),
        relay_url: None,
        auth_kind: MobileAuthKind::TrustedPeer,
        credential: String::new(),
        initial_interaction_mode: MobileInteractionMode::MousePointer,
        quality_preset: MobileQualityPreset::Auto,
        target_fps: 60,
        audio_enabled: false,
        max_screen_fps: 60,
        allow_unattended_fallback: false,
    };

    block_on_current_thread(async {
        let session = Arc::clone(&rt)
            .connect_session(req, listener.clone())
            .await
            .expect("connect session");

        // 模拟切网瞬间连续到达的多次网络拓扑变更通知，验证单飞合并与无红框平滑重连。
        for _ in 0..3 {
            Arc::clone(&rt).notify_network_changed();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while tokio::time::Instant::now() < deadline {
            if accepted_count.load(Ordering::SeqCst) >= 2
                && session.snapshot().phase == MobileSessionPhase::Streaming
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }

        assert!(
            accepted_count.load(Ordering::SeqCst) >= 2,
            "host should accept reconnected session after network switch burst, got {}",
            accepted_count.load(Ordering::SeqCst)
        );
        assert_eq!(session.snapshot().phase, MobileSessionPhase::Streaming);
        assert!(
            listener.errors.lock().unwrap().is_empty(),
            "network switch auto-reconnect must not emit blocking session errors, got {:?}",
            listener.errors.lock().unwrap()
        );
        assert!(
            listener
                .snapshots
                .lock()
                .unwrap()
                .iter()
                .any(|s| s.phase == MobileSessionPhase::Reconnecting),
            "network switch auto-reconnect should surface non-blocking Reconnecting phase"
        );

        Arc::clone(&session)
            .disconnect("test complete".to_owned())
            .await
            .expect("clean disconnect");
    });
}

#[test]
fn network_auto_reconnect_fast_fails_on_auth_rejection() {
    let dir = tempdir().expect("tempdir");
    let rt = MobileCoreRuntime::create(
        MobileRuntimeConfig {
            files_dir: dir.path().join("files").to_string_lossy().into_owned(),
            cache_dir: dir.path().join("cache").to_string_lossy().into_owned(),
            device_name: "Android AuthRejectTest".to_owned(),
            client_os: Some("android".to_owned()),
        },
        Arc::new(SessionTestKeychain::default()),
    )
    .expect("create runtime");

    let reject_reason = "远端已撤销信任凭据，请重新验证".to_owned();
    let reject_reason_host = reject_reason.clone();
    let accepted_count = Arc::new(AtomicUsize::new(0));
    let accepted_host = Arc::clone(&accepted_count);

    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let host_rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        host_rt.block_on(async move {
            let mut cfg = EndpointConfig::loopback();
            cfg.bind_loopback_only = true;
            let host_ep = Arc::new(IrohTransportEndpoint::bind(cfg).await.unwrap());
            let mut addr = host_ep.local_peer_address().unwrap();
            if addr.direct_addrs.is_empty() {
                let bound = host_ep.current_endpoint().unwrap().bound_sockets();
                addr.direct_addrs = bound.into_iter().map(|s| s.to_string()).collect();
            }
            let ticket = build_share_ticket(
                addr,
                Some("Win11-AuthReject".to_owned()),
                Some(DeviceOs::Windows),
            )
            .unwrap();
            ready_tx.send(ticket).unwrap();

            // 第一次连接正常完成握手；随后重连时拒绝鉴权，验证快速失败而不反复退避重试。
            if let Ok(Ok(peer_box)) =
                tokio::time::timeout(Duration::from_secs(10), host_ep.accept()).await
            {
                let peer: Arc<dyn PeerTransport> = Arc::from(peer_box);
                complete_handshake(peer.as_ref()).await;
                accepted_host.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(80)).await;
                drop(peer);
            }

            if let Ok(Ok(peer_box)) =
                tokio::time::timeout(Duration::from_secs(10), host_ep.accept()).await
            {
                let peer: Arc<dyn PeerTransport> = Arc::from(peer_box);
                accepted_host.fetch_add(1, Ordering::SeqCst);
                let _ = peer.recv_control().await;
                let _ = peer
                    .send_control(&ControlMessage::AuthChallenge {
                        nonce: [0x55; 32],
                        methods: vec![AuthMethod::TrustedPeerKey],
                    })
                    .await;
                let _ = peer.recv_control().await;
                let _ = peer
                    .send_control(&ControlMessage::AuthResult {
                        accepted: false,
                        reason: Some(reject_reason_host),
                        granted_mode: AccessMode::ViewOnly,
                    })
                    .await;
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        });
    });

    let ticket = ready_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    let listener = Arc::new(RecordingSessionListener::default());
    let req = MobileConnectRequest {
        ticket_or_endpoint: ticket,
        device_id: None,
        direct_addrs: Vec::new(),
        relay_url: None,
        auth_kind: MobileAuthKind::TrustedPeer,
        credential: String::new(),
        initial_interaction_mode: MobileInteractionMode::MousePointer,
        quality_preset: MobileQualityPreset::Auto,
        target_fps: 60,
        audio_enabled: false,
        max_screen_fps: 60,
        allow_unattended_fallback: false,
    };

    block_on_current_thread(async {
        let session = Arc::clone(&rt)
            .connect_session(req, listener.clone())
            .await
            .expect("connect session");

        let started = Instant::now();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
        while tokio::time::Instant::now() < deadline {
            if session.snapshot().phase == MobileSessionPhase::Failed {
                break;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }

        assert_eq!(
            session.snapshot().phase,
            MobileSessionPhase::Failed,
            "AuthFailed during auto-reconnect must transition to Failed"
        );
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "AuthFailed must fast-fail without exhausting all 6 backoff rounds"
        );
        assert_eq!(accepted_count.load(Ordering::SeqCst), 2);
        let errors = listener.errors.lock().unwrap().clone();
        assert!(
            errors.iter().any(|e| e.contains(&reject_reason)),
            "on_session_error must surface auth rejection reason, got {errors:?}"
        );
    });
}

async fn complete_handshake(peer: &dyn PeerTransport) {
    let Some(ControlMessage::Hello(_)) = peer.recv_control().await.unwrap() else {
        panic!("expected Hello");
    };
    peer.send_control(&ControlMessage::AuthChallenge {
        nonce: [0x44; 32],
        methods: vec![AuthMethod::TrustedPeerKey],
    })
    .await
    .unwrap();
    let Some(ControlMessage::AuthResponse(_)) = peer.recv_control().await.unwrap() else {
        panic!("expected AuthResponse");
    };
    peer.send_control(&ControlMessage::AuthResult {
        accepted: true,
        reason: None,
        granted_mode: AccessMode::FullControl,
    })
    .await
    .unwrap();
    let _ = peer.recv_control().await.unwrap();
    peer.send_control(&ControlMessage::DisplayTopology(vec![
        DisplayDescriptor::default(),
    ]))
    .await
    .unwrap();
    peer.send_control(&ControlMessage::HostInfo {
        host_os: DeviceOs::Windows,
        host_name: "Win11-Test".to_owned(),
        capabilities: HostPlatformCapabilities::default(),
    })
    .await
    .unwrap();
    peer.send_control(&ControlMessage::NegotiateStream(StreamNegotiation {
        selected_codec: VideoCodecKind::Hevc,
        chroma: ChromaSubsampling::Yuv420,
        color_depth: ColorDepth::Bit8,
        width: 1920,
        height: 1080,
        target_fps: 60,
        initial_bitrate_kbps: 4_000,
        display_id: 0,
        audio_enabled: false,
        true_opus_enabled: true,
        adjustment_reasons: Vec::new(),
    }))
    .await
    .unwrap();
}

fn block_on_current_thread<F: std::future::Future>(fut: F) -> F::Output {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(fut)
}
