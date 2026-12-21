//! 远端已安装应用「快速启动」（`list_remote_apps` / `launch_remote_app`）与
//! 本地 TCP「端口映射」（`MobilePortForwardClient` 冲突探测、特权端口推荐、Plane 3 全双工转发与零残留重绑）端到端测试。
//!
//! @author kongweiguang

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use nndesk_application::{
    BulkChannelKind,
    ports::transport::{BulkStream, PeerTransport, TransportEndpoint},
};
use nndesk_domain::{
    AccessMode, ChromaSubsampling, ColorDepth, DeviceOs, PortProtocol, VideoCodecKind,
};
use nndesk_mobile_core::{
    MobileAuthKind, MobileCoreRuntime, MobileError, MobileMasterKeyProvider,
    MobilePortForwardListener, MobilePortForwardTunnel, MobilePortTunnelState, MobileRemoteAppItem,
    MobileRuntimeConfig, MobileToolTarget,
};
use nndesk_protocol::{
    AuthMethod, BulkFrame, ControlMessage, DisplayDescriptor, HostPlatformCapabilities,
    InstalledAppDescriptor, PortForwardFrame, StreamNegotiation, SystemControlKind,
};
use nndesk_transport::{EndpointConfig, IrohTransportEndpoint, build_share_ticket};
use tempfile::tempdir;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

#[derive(Default)]
struct DummyKeyProvider {
    key: Mutex<Option<Vec<u8>>>,
}

impl MobileMasterKeyProvider for DummyKeyProvider {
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
struct RecordingPortListener {
    snapshots: Mutex<Vec<Vec<MobilePortForwardTunnel>>>,
}

impl MobilePortForwardListener for RecordingPortListener {
    fn on_tunnels_updated(&self, tunnels: Vec<MobilePortForwardTunnel>) {
        self.snapshots.lock().unwrap().push(tunnels);
    }
}

#[test]
fn local_port_check_rejects_privileged_and_occupied_ports_with_valid_suggestions() {
    let dir = tempdir().expect("tempdir");
    let rt = MobileCoreRuntime::create(
        MobileRuntimeConfig {
            files_dir: dir.path().join("files").to_string_lossy().into_owned(),
            cache_dir: dir.path().join("cache").to_string_lossy().into_owned(),
            device_name: "Pixel 8".to_owned(),
            client_os: None,
        },
        Arc::new(DummyKeyProvider::default()),
    )
    .expect("create runtime");

    // 1. Android/Linux < 1024 特权端口（如 SSH 22）必须提示不可直接绑定并推荐 >= 10022 空闲端口
    let ssh_check = rt.check_local_tcp_port(22);
    assert!(!ssh_check.available);
    assert!(ssh_check.suggested_port >= 10_022);
    assert!(ssh_check.reason.is_some());

    // 2. 已被本机进程占用的端口必须返回 available = false 并给出另一可用端口
    let occupied = std::net::TcpListener::bind("127.0.0.1:0").expect("bind occupied");
    let occupied_port = i32::from(occupied.local_addr().unwrap().port());
    let conflict_check = rt.check_local_tcp_port(occupied_port);
    assert!(!conflict_check.available);
    assert_ne!(conflict_check.suggested_port, occupied_port);
    assert!(conflict_check.suggested_port >= 1024);
}

#[test]
fn quick_launch_apps_and_port_forward_tunnel_work_end_to_end_over_quic() {
    let dir = tempdir().expect("tempdir");
    let rt = MobileCoreRuntime::create(
        MobileRuntimeConfig {
            files_dir: dir.path().join("files").to_string_lossy().into_owned(),
            cache_dir: dir.path().join("cache").to_string_lossy().into_owned(),
            device_name: "Pixel 8".to_owned(),
            client_os: None,
        },
        Arc::new(DummyKeyProvider::default()),
    )
    .expect("create runtime");

    type LaunchedAppEntry = (String, String, Vec<String>);
    let launched_records: Arc<Mutex<Vec<LaunchedAppEntry>>> = Arc::new(Mutex::new(Vec::new()));
    let launched_ref = Arc::clone(&launched_records);

    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let host_rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        host_rt.block_on(async move {
            // 启动模拟远端电脑本地 Web 服务（127.0.0.1:<web_port>）
            let web_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let web_port = web_listener.local_addr().unwrap().port();
            tokio::spawn(async move {
                while let Ok((mut sock, _)) = web_listener.accept().await {
                    tokio::spawn(async move {
                        let mut req_buf = [0u8; 1024];
                        let _ = sock.read(&mut req_buf).await;
                        let body = "NNDESK_PORT_FORWARD_OK";
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                        let _ = sock.shutdown().await;
                    });
                }
            });

            // 启动真实 Iroh QUIC 被控端节点
            let mut host_cfg = EndpointConfig::loopback();
            host_cfg.bind_loopback_only = true;
            let host_ep = Arc::new(IrohTransportEndpoint::bind(host_cfg).await.unwrap());
            let mut addr = host_ep.local_peer_address().unwrap();
            if addr.direct_addrs.is_empty() {
                let bound = host_ep.current_endpoint().unwrap().bound_sockets();
                addr.direct_addrs = bound.into_iter().map(|s| s.to_string()).collect();
            }
            let ticket =
                build_share_ticket(addr, Some("Win11-Dev".to_owned()), Some(DeviceOs::Windows))
                    .unwrap();
            ready_tx.send((ticket, web_port)).unwrap();

            if let Ok(peer_box) = host_ep.accept().await {
                let peer: Arc<dyn PeerTransport> = Arc::from(peer_box);
                complete_minimal_host_handshake(peer.as_ref()).await;

                let peer_bulk = Arc::clone(&peer);
                tokio::spawn(async move {
                    while let Ok(Some((kind, stream))) = peer_bulk.accept_bulk_stream().await {
                        if kind == BulkChannelKind::PortForward {
                            tokio::spawn(serve_port_forward_stream(stream));
                        }
                    }
                });

                while let Ok(Some(msg)) = peer.recv_control().await {
                    match msg {
                        ControlMessage::ListInstalledApps => {
                            let apps = vec![
                                InstalledAppDescriptor {
                                    name: "Visual Studio Code".to_owned(),
                                    executable_path: "C:\\Program Files\\Microsoft VS Code\\Code.exe"
                                        .to_owned(),
                                    icon_key: Some("code".to_owned()),
                                },
                                InstalledAppDescriptor {
                                    name: "Google Chrome".to_owned(),
                                    executable_path:
                                        "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe"
                                            .to_owned(),
                                    icon_key: Some("browser".to_owned()),
                                },
                            ];
                            let _ = peer
                                .send_control(&ControlMessage::InstalledAppsList { apps })
                                .await;
                        }
                        ControlMessage::LaunchRemoteApp {
                            name,
                            executable_path,
                            args,
                        } => {
                            if executable_path.contains("forbidden") {
                                let _ = peer
                                    .send_control(&ControlMessage::SystemControlAck {
                                        action: SystemControlKind::LaunchApp,
                                        accepted: false,
                                        detail: Some("目标可执行文件路径不存在".to_owned()),
                                    })
                                    .await;
                            } else {
                                launched_ref.lock().unwrap().push((
                                    name,
                                    executable_path,
                                    args,
                                ));
                                let _ = peer
                                    .send_control(&ControlMessage::SystemControlAck {
                                        action: SystemControlKind::LaunchApp,
                                        accepted: true,
                                        detail: None,
                                    })
                                    .await;
                            }
                        }
                        ControlMessage::Ping { seq, client_ts_us } => {
                            let _ = peer
                                .send_control(&ControlMessage::Pong {
                                    seq,
                                    client_ts_us,
                                    host_rx_us: client_ts_us,
                                })
                                .await;
                        }
                        _ => {}
                    }
                }
            }
        });
    });

    let (ticket, remote_web_port) = ready_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    let target = MobileToolTarget {
        active_session_handle: None,
        ticket_or_endpoint: ticket,
        device_id: None,
        direct_addrs: Vec::new(),
        relay_url: None,
        auth_kind: MobileAuthKind::TrustedPeer,
        credential: String::new(),
    };

    let test_rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();

    test_rt.block_on(async {
        // 1. 验证远端已安装应用枚举
        let apps = Arc::clone(&rt)
            .list_remote_apps(target.clone())
            .await
            .expect("list remote apps");
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].name, "Visual Studio Code");
        assert_eq!(apps[0].icon_key.as_deref(), Some("code"));

        // 2. 验证一键启动远端应用及错误回执透传
        let mut launch_item = apps[0].clone();
        launch_item.args = vec!["--reuse-window".to_owned()];
        Arc::clone(&rt)
            .launch_remote_app(target.clone(), launch_item)
            .await
            .expect("launch remote app");
        let recorded = launched_records.lock().unwrap().clone();
        assert_eq!(recorded.len(), 1);
        assert_eq!(recorded[0].0, "Visual Studio Code");
        assert_eq!(recorded[0].2, vec!["--reuse-window".to_owned()]);

        let bad_launch = Arc::clone(&rt)
            .launch_remote_app(
                target.clone(),
                MobileRemoteAppItem {
                    name: "Bad".to_owned(),
                    executable_path: "C:\\forbidden\\missing.exe".to_owned(),
                    icon_key: None,
                    args: Vec::new(),
                    ..Default::default()
                },
            )
            .await;
        assert!(matches!(
            bad_launch,
            Err(MobileError::PermissionDenied { .. })
        ));

        // 3. 验证本地 TCP 端口映射全双工 HTTP 连通、冲突拦截与移除后同端口零残留重绑
        let listener = Arc::new(RecordingPortListener::default());
        let pf_client = Arc::clone(&rt)
            .open_port_forward_client(target, listener.clone())
            .await
            .expect("open port forward client");

        let tunnel = Arc::clone(&pf_client)
            .add_tunnel(
                "Web 服务".to_owned(),
                0,
                "127.0.0.1".to_owned(),
                i32::from(remote_web_port),
            )
            .await
            .expect("add tunnel");
        assert_eq!(tunnel.state, MobilePortTunnelState::Listening);
        assert!(tunnel.local_port >= 1024);
        assert_eq!(
            tunnel.local_url_hint.as_deref(),
            Some(format!("http://127.0.0.1:{}", tunnel.local_port).as_str())
        );

        // 同端口重复添加必须被拦截
        let dup_err = Arc::clone(&pf_client)
            .add_tunnel(
                "Dup".to_owned(),
                tunnel.local_port,
                "127.0.0.1".to_owned(),
                i32::from(remote_web_port),
            )
            .await;
        assert!(matches!(dup_err, Err(MobileError::Conflict { .. })));

        // 模拟手机本地浏览器/curl 请求 127.0.0.1:<local_port> 并执行 TCP 半关闭写端
        let mut client_sock = TcpStream::connect(("127.0.0.1", tunnel.local_port as u16))
            .await
            .expect("connect local forwarded port");
        client_sock
            .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .unwrap();
        client_sock.shutdown().await.unwrap();
        let mut http_resp = Vec::new();
        client_sock.read_to_end(&mut http_resp).await.unwrap();
        let resp_text = String::from_utf8_lossy(&http_resp);
        assert!(
            resp_text.contains("NNDESK_PORT_FORWARD_OK"),
            "resp={resp_text}"
        );

        tokio::time::sleep(Duration::from_millis(40)).await;
        let current = pf_client.list_tunnels();
        assert_eq!(current.len(), 1);
        assert_eq!(current[0].total_connections, 1);
        assert!(current[0].bytes_tx > 0);
        assert!(current[0].bytes_rx > 0);

        // 移除隧道后必须 0ms 立即释放本地 Socket，允许立即重绑完全相同的端口
        let bound_port = tunnel.local_port;
        assert!(
            Arc::clone(&pf_client)
                .remove_tunnel(tunnel.rule_id)
                .await
                .expect("remove tunnel")
        );
        let rebound = Arc::clone(&pf_client)
            .add_tunnel(
                "Web 重绑".to_owned(),
                bound_port,
                "127.0.0.1".to_owned(),
                i32::from(remote_web_port),
            )
            .await
            .expect("rebind same local port immediately without EADDRINUSE");
        assert_eq!(rebound.local_port, bound_port);

        Arc::clone(&pf_client).close_client().await;
        // 关闭客户端后该端口可被操作系统直接再次绑定
        let verify_free = std::net::TcpListener::bind(("127.0.0.1", bound_port as u16));
        assert!(
            verify_free.is_ok(),
            "local socket must be released after close_client"
        );
    });
}

async fn complete_minimal_host_handshake(peer: &dyn PeerTransport) {
    let Some(ControlMessage::Hello(hello)) = peer.recv_control().await.unwrap() else {
        panic!("expected Hello");
    };
    assert!(
        hello.capabilities.supported_codecs.is_empty(),
        "lightweight tool connection must declare empty video codecs"
    );
    peer.send_control(&ControlMessage::AuthChallenge {
        nonce: [0x22; 32],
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
        host_name: "Win11-Dev".to_owned(),
        capabilities: HostPlatformCapabilities {
            supports_quick_launch: true,
            ..HostPlatformCapabilities::default()
        },
    })
    .await
    .unwrap();
    peer.send_control(&ControlMessage::NegotiateStream(StreamNegotiation {
        selected_codec: VideoCodecKind::H264,
        chroma: ChromaSubsampling::Yuv420,
        color_depth: ColorDepth::Bit8,
        width: 1920,
        height: 1080,
        target_fps: 30,
        initial_bitrate_kbps: 2_000,
        display_id: 0,
        audio_enabled: false,
        true_opus_enabled: true,
        adjustment_reasons: Vec::new(),
    }))
    .await
    .unwrap();
}

async fn serve_port_forward_stream(stream: Box<dyn BulkStream>) {
    let Ok(Some(BulkFrame::PortForward(PortForwardFrame::Open {
        stream_id,
        protocol,
        target_host,
        target_port,
        ..
    }))) = stream.recv_frame().await
    else {
        return;
    };
    assert_eq!(protocol, PortProtocol::Tcp);
    let mut tcp = TcpStream::connect((target_host.as_str(), target_port))
        .await
        .expect("connect target web server");
    stream
        .send_frame(&BulkFrame::PortForward(PortForwardFrame::OpenAck {
            stream_id,
            accepted: true,
            reason: None,
        }))
        .await
        .unwrap();

    if let Ok(Some(BulkFrame::PortForward(PortForwardFrame::Data { payload, .. }))) =
        stream.recv_frame().await
    {
        tcp.write_all(&payload).await.unwrap();
    }
    let mut buf = Vec::new();
    tcp.read_to_end(&mut buf).await.unwrap();
    stream
        .send_frame(&BulkFrame::PortForward(PortForwardFrame::Data {
            stream_id,
            payload: buf,
        }))
        .await
        .unwrap();
    let _ = stream
        .send_frame(&BulkFrame::PortForward(PortForwardFrame::Close {
            stream_id,
            reason: None,
        }))
        .await;
    let _ = stream.close().await;
}
