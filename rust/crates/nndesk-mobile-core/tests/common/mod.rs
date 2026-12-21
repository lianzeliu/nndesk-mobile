//! 共享内核外置集成测试公共夹具：
//! 提供模拟安全密钥库、iOS 自建服 HTTP 注册桩、视频帧收集器及真实 Loopback Iroh QUIC 远控主机握手桩，
//! 供多会话重连与后台媒体门控测试复用，保持各测试文件精炼且严格低于 500 行上限。
//!
//! @author kongweiguang

use std::{
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use nndesk_application::ports::transport::{PeerTransport, TransportEndpoint};
use nndesk_domain::{AccessMode, ChromaSubsampling, ColorDepth, DeviceOs, VideoCodecKind};
use nndesk_mobile_core::{
    MobileCursorSnapshot, MobileEncodedVideoFrame, MobileMasterKeyProvider, MobileSessionListener,
    MobileSessionSnapshot, MobileVideoFrameSink,
};
use nndesk_protocol::{
    AuthMethod, ControlMessage, DisplayDescriptor, HostPlatformCapabilities, StreamNegotiation,
};
use nndesk_transport::{EndpointConfig, IrohTransportEndpoint, build_share_ticket};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

/// 内存态 `MobileMasterKeyProvider` 测试替身。
#[derive(Default)]
pub struct InMemoryKeychainMock {
    key: Mutex<Option<Vec<u8>>>,
}

impl MobileMasterKeyProvider for InMemoryKeychainMock {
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

/// 返回损坏短密钥以验证中性化错误提示文案的测试替身。
pub struct CorruptShortKeychainMock;

impl MobileMasterKeyProvider for CorruptShortKeychainMock {
    fn load_master_key(&self) -> Option<Vec<u8>> {
        Some(vec![0xAA; 12])
    }

    fn store_master_key(&self, _key: Vec<u8>) {}

    fn delete_master_key(&self) {}
}

/// 线程安全的宿主侧视频帧收集器。
#[derive(Default)]
pub struct FrameCollectingSink {
    pub frames: Mutex<Vec<MobileEncodedVideoFrame>>,
}

impl MobileVideoFrameSink for FrameCollectingSink {
    fn on_video_frame(&self, frame: MobileEncodedVideoFrame) {
        self.frames.lock().unwrap().push(frame);
    }
}

/// 满足 `MobileSessionListener` 契约的轻量测试监听器。
#[derive(Default)]
pub struct NoopSessionListener;

impl MobileSessionListener for NoopSessionListener {
    fn on_session_snapshot_changed(&self, _snapshot: MobileSessionSnapshot) {}
    fn on_video_size_changed(&self, _display_id: i32, _width: i32, _height: i32) {}
    fn on_cursor_updated(&self, _cursor: MobileCursorSnapshot) {}
    fn on_remote_clipboard_text(&self, _text: String) {}
    fn on_system_control_ack(&self, _action: String, _accepted: bool, _detail: Option<String>) {}
    fn on_session_error(&self, _message: String) {}
}

/// 启动模拟 `nndesk-server` 登录与设备注册同步的最小本地 HTTP 桩。
pub fn spawn_mock_ios_account_server(
    ios_ep_srv: String,
    mac_host_ep: &'static str,
    android_peer_ep: &'static str,
) -> (SocketAddr, Arc<Mutex<String>>) {
    let captured_register_body = Arc::new(Mutex::new(String::new()));
    let body_ref = Arc::clone(&captured_register_body);
    let (addr_tx, addr_rx) = std::sync::mpsc::channel();

    std::thread::spawn(move || {
        let sys = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        sys.block_on(async move {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            addr_tx.send(listener.local_addr().unwrap()).unwrap();
            while let Ok(Ok((mut sock, _))) =
                tokio::time::timeout(Duration::from_secs(5), listener.accept()).await
            {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]).into_owned();
                let first_line = req_str.lines().next().unwrap_or("");

                let body = if first_line.starts_with("POST /api/v1/auth/login") {
                    r#"{"token":"tok_ios_1","expires_at":"2030-01-01T00:00:00Z","user":{"id":"u_ios","username":"qa_ios_user"}}"#
                        .to_owned()
                } else if first_line.starts_with("GET /api/v1/health") {
                    r#"{"status":"ok","version":"0.2.0","relay_url":null,"embedded_relay_enabled":false,"registration_mode":"open"}"#
                        .to_owned()
                } else if first_line.starts_with("POST /api/v1/devices/register") {
                    *body_ref.lock().unwrap() = req_str.clone();
                    format!(
                        r#"{{"endpoint_id":"{ios_ep_srv}","name":"nnDesk iOS","os":"ios","role":"controller","favorite":false,"relay_url":null,"direct_addrs":[],"last_seen_at":"2026-12-06T00:00:00Z","online":true}}"#
                    )
                } else if first_line.starts_with("GET /api/v1/devices") {
                    format!(
                        r#"{{"devices":[{{"endpoint_id":"{mac_host_ep}","name":"Mac-Studio","os":"macos","role":"host","favorite":true,"relay_url":null,"direct_addrs":["192.168.1.88:9999"],"last_seen_at":"2026-12-06T00:00:00Z","online":true}},{{"endpoint_id":"{ios_ep_srv}","name":"nnDesk iOS","os":"ios","role":"controller","favorite":false,"relay_url":null,"direct_addrs":[],"last_seen_at":"2026-12-06T00:00:00Z","online":true}},{{"endpoint_id":"{android_peer_ep}","name":"Pixel","os":"android","role":"controller","favorite":false,"relay_url":null,"direct_addrs":[],"last_seen_at":"2026-12-06T00:00:00Z","online":true}}],"controller_endpoint_ids":["{ios_ep_srv}","{android_peer_ep}"]}}"#
                    )
                } else {
                    r#"{"ok":true}"#.to_owned()
                };

                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
    });

    (addr_rx.recv().unwrap(), captured_register_body)
}

/// 启动本地 `127.0.0.1` Loopback Iroh QUIC 模拟被控端，最多接纳 `max_accepts` 次会话或重连握手。
pub fn spawn_loopback_session_host(max_accepts: usize) -> (String, Arc<AtomicUsize>) {
    let accepted_count = Arc::new(AtomicUsize::new(0));
    let accepted_ref = Arc::clone(&accepted_count);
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
                Some("Loopback-Host".to_owned()),
                Some(DeviceOs::Windows),
            )
            .unwrap();
            ready_tx.send(ticket).unwrap();

            for _ in 0..max_accepts {
                let Ok(Ok(peer_box)) =
                    tokio::time::timeout(Duration::from_secs(12), host_ep.accept()).await
                else {
                    break;
                };
                let peer: Arc<dyn PeerTransport> = Arc::from(peer_box);
                let count_clone = Arc::clone(&accepted_ref);
                tokio::spawn(async move {
                    complete_session_handshake(peer.as_ref()).await;
                    count_clone.fetch_add(1, Ordering::SeqCst);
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
            tokio::time::sleep(Duration::from_millis(200)).await;
        });
    });

    let ticket = ready_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    (ticket, accepted_count)
}

async fn complete_session_handshake(peer: &dyn PeerTransport) {
    let Some(ControlMessage::Hello(_)) = peer.recv_control().await.unwrap() else {
        panic!("expected Hello");
    };
    peer.send_control(&ControlMessage::AuthChallenge {
        nonce: [0x33; 32],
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
        host_name: "Loopback-Host".to_owned(),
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
        audio_enabled: true,
        true_opus_enabled: true,
        adjustment_reasons: Vec::new(),
    }))
    .await
    .unwrap();
}
