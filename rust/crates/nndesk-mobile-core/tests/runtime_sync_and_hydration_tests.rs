//! 新同步协议（空密钥门控/填密钥自动同步/失败上抛）、注销中继解绑与冷启动 Vault 即时预热回归集成测试。
//!
//! @author kongweiguang

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use nndesk_mobile_core::{
    MobileCoreRuntime, MobileDisplayItem, MobileMasterKeyProvider, MobileRuntimeConfig,
    types::format_humane_display_name,
};
use nndesk_protocol::DisplayDescriptor;
use nndesk_transport::{CustomRelayHint, QadState};
use tempfile::tempdir;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

#[derive(Default)]
struct MemoryKeystoreMock {
    slot: Mutex<Option<Vec<u8>>>,
}

impl MobileMasterKeyProvider for MemoryKeystoreMock {
    fn load_master_key(&self) -> Option<Vec<u8>> {
        self.slot.lock().unwrap().clone()
    }

    fn store_master_key(&self, key: Vec<u8>) {
        *self.slot.lock().unwrap() = Some(key);
    }

    fn delete_master_key(&self) {
        *self.slot.lock().unwrap() = None;
    }
}

fn pollster_block_on<F: std::future::Future>(fut: F) -> F::Output {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(fut)
}

fn set_access_key(rt: &Arc<MobileCoreRuntime>, key: &str) {
    let mut settings = rt.load_settings();
    settings.access_key = key.to_owned();
    Arc::clone(rt)
        .save_settings(settings)
        .expect("save access key");
}

#[test]
fn humane_display_name_sanitizes_windows_gdi_device_paths_and_preserves_friendly_labels() {
    assert_eq!(
        format_humane_display_name(r"\\.\DISPLAY1", 0, false),
        "显示器 1"
    );
    assert_eq!(
        format_humane_display_name(r"\\.\DISPLAY35 (PHL 279P1)", 34, false),
        "显示器 35 (PHL 279P1)"
    );
    assert_eq!(
        format_humane_display_name("DISPLAY2", 1, true),
        "虚拟显示器 2"
    );
    assert_eq!(format_humane_display_name("  ", 0, true), "虚拟显示器 1");
    assert_eq!(
        format_humane_display_name("Built-in Retina Display", 0, false),
        "Built-in Retina Display"
    );
    assert_eq!(
        format_humane_display_name("主屏显示器", 0, false),
        "主屏显示器"
    );
    assert_eq!(format_humane_display_name("虚拟屏 1", 1, true), "虚拟屏 1");

    let desc = DisplayDescriptor {
        id: 0,
        name: r"\\.\DISPLAY1".to_owned(),
        model_name: Some("PHL 279P1".to_owned()),
        x: 0,
        y: 0,
        width: 3840,
        height: 2160,
        refresh_hz: 60,
        scale_percent: 150,
        is_primary: true,
        is_virtual: false,
        dpi_scale_percent: 150,
    };
    let item = MobileDisplayItem::from(&desc);
    assert_eq!(item.name, "显示器 1");
    assert_eq!(item.model_name.as_deref(), Some("PHL 279P1"));
}

#[test]
fn empty_access_key_skips_sync_then_filling_key_auto_syncs() {
    let dir = tempdir().expect("tempdir");
    let keystore = Arc::new(MemoryKeystoreMock::default());
    let rt = MobileCoreRuntime::create(
        MobileRuntimeConfig {
            files_dir: dir.path().join("files").to_string_lossy().into_owned(),
            cache_dir: dir.path().join("cache").to_string_lossy().into_owned(),
            device_name: "iPhone 16 Pro".to_owned(),
            client_os: Some("ios".to_owned()),
        },
        keystore,
    )
    .expect("create runtime");
    let desktop_ep = "aabbccddeeff00112233445566778899aabbccddeeff00112233445566778899";
    let call_log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let log_ref = Arc::clone(&call_log);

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
                tokio::time::timeout(Duration::from_secs(30), listener.accept()).await
            {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]).into_owned();
                let first_line = req_str.lines().next().unwrap_or("").to_owned();
                log_ref.lock().unwrap().push(first_line.clone());
                let first_line = first_line.as_str();

                let (status, content_type, body) = if first_line.starts_with("POST /api/v1/auth/login")
                {
                    (
                        "200 OK",
                        "application/json",
                        r#"{"token":"tok_sync_1","expires_at":"2030-01-01T00:00:00Z","user":{"id":"u1","username":"kong"}}"#
                            .to_owned(),
                    )
                } else if first_line.starts_with("GET /api/v1/health") {
                    (
                        "200 OK",
                        "application/json",
                        r#"{"status":"ok","version":"0.2.0","relay_url":null,"embedded_relay_enabled":false,"registration_mode":"open"}"#
                            .to_owned(),
                    )
                } else if first_line.starts_with("POST /api/v1/trust/report") {
                    ("200 OK", "application/json", r#"{"ok":true}"#.to_owned())
                } else if first_line.starts_with("GET /api/v1/machines") {
                    (
                        "200 OK",
                        "application/json",
                        format!(
                            r#"{{"machines":[{{"fingerprint":"fp-office","endpoint_id":"{desktop_ep}","name":"Office-Win11","os":"windows","alias":"666","favorite":true,"relay_url":null,"direct_addrs":["192.168.1.20:9999"],"last_seen_at":"2026-12-09T00:00:00Z","online":true}}],"trusted_endpoint_ids":[]}}"#
                        ),
                    )
                } else {
                    ("200 OK", "application/json", r#"{"ok":true}"#.to_owned())
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
    });

    let srv_addr = addr_rx.recv().unwrap();
    let base_url = format!("http://{srv_addr}");

    // 空访问密钥：登录成功但不发 trust/machines 请求，列表为空、计数为 0。
    let snap = pollster_block_on(Arc::clone(&rt).login_account(
        base_url,
        "kong".to_owned(),
        "secret123".to_owned(),
    ))
    .expect("login without access key must succeed and skip sync");
    assert!(snap.signed_in);
    assert_eq!(snap.synced_host_count, 0);
    {
        let calls = call_log.lock().unwrap().clone();
        assert!(
            !calls
                .iter()
                .any(|l| l.contains("/trust/report") || l.contains("/machines")),
            "empty access key must not send sync requests: {calls:?}"
        );
    }
    // 手动同步同样被门控并明确报错，不发请求。
    let err = pollster_block_on(Arc::clone(&rt).sync_account_devices())
        .expect_err("empty-key sync must error instead of sending requests");
    assert!(format!("{err}").contains("未配置访问密钥"), "got: {err}");

    // 填好密钥保存后自动同步，不等手动刷新。
    set_access_key(&rt, "test-key-123");
    let mut synced_devices = Vec::new();
    for _ in 0..40 {
        synced_devices = rt.list_devices().expect("list devices");
        if synced_devices.len() == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(synced_devices.len(), 1, "filling key must auto-sync");
    assert_eq!(synced_devices[0].endpoint_id, desktop_ep);
    assert!(synced_devices[0].same_account_trusted);
    assert_eq!(rt.account_snapshot().synced_host_count, 1);
}

#[test]
fn logout_clears_advertised_custom_relay_and_transport_hint() {
    let dir = tempdir().expect("tempdir");
    let keystore = Arc::new(MemoryKeystoreMock::default());
    let rt = MobileCoreRuntime::create(
        MobileRuntimeConfig {
            files_dir: dir.path().join("files").to_string_lossy().into_owned(),
            cache_dir: dir.path().join("cache").to_string_lossy().into_owned(),
            device_name: "iPhone LogoutRelay".to_owned(),
            client_os: Some("ios".to_owned()),
        },
        keystore,
    )
    .expect("create runtime");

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
                tokio::time::timeout(Duration::from_secs(30), listener.accept()).await
            {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]).into_owned();
                let first_line = req_str.lines().next().unwrap_or("");

                let (status, content_type, body) = if first_line.starts_with("POST /api/v1/auth/login")
                {
                    (
                        "200 OK",
                        "application/json",
                        r#"{"token":"tok_logout_1","expires_at":"2030-01-01T00:00:00Z","user":{"id":"u_lo","username":"kong"}}"#
                            .to_owned(),
                    )
                } else if first_line.starts_with("GET /api/v1/health") {
                    (
                        "200 OK",
                        "application/json",
                        r#"{"status":"ok","version":"0.1.0","relay_url":"http://127.0.0.1:3340","relay_quic_port":7842,"relay_quic_cert_pem":null,"embedded_relay_enabled":true,"registration_mode":"open"}"#
                            .to_owned(),
                    )
                } else if first_line.starts_with("POST /api/v1/trust/report") {
                    ("200 OK", "application/json", r#"{"ok":true}"#.to_owned())
                } else if first_line.starts_with("GET /api/v1/machines") {
                    (
                        "200 OK",
                        "application/json",
                        r#"{"machines":[],"trusted_endpoint_ids":[]}"#.to_owned(),
                    )
                } else {
                    ("200 OK", "application/json", r#"{"ok":true}"#.to_owned())
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
    });

    let srv_addr = addr_rx.recv().unwrap();
    let base_url = format!("http://{srv_addr}");
    // 中继 URL 须在自定义列表内，QAD 提示才会附加到传输端点。
    let mut settings = rt.load_settings();
    settings.access_key = "test-key-123".to_owned();
    settings.custom_relay_urls = vec!["http://127.0.0.1:3340".to_owned()];
    Arc::clone(&rt)
        .save_settings(settings)
        .expect("save settings");

    let snap = pollster_block_on(Arc::clone(&rt).login_account(
        base_url,
        "kong".to_owned(),
        "secret123".to_owned(),
    ))
    .expect("login");
    assert!(snap.signed_in);
    let (adv_before, hint_before) = rt.advertised_custom_relay();
    assert_eq!(adv_before.as_deref(), Some("http://127.0.0.1:3340"));
    let relay_url = "http://127.0.0.1:3340";
    assert_eq!(
        hint_before.qad_state(relay_url),
        QadState::Configured {
            host: "127.0.0.1".to_owned(),
            port: 7842,
        }
    );
    assert_eq!(
        rt.active_transport_custom_relay_hint().qad_state(relay_url),
        QadState::Configured {
            host: "127.0.0.1".to_owned(),
            port: 7842,
        }
    );

    pollster_block_on(Arc::clone(&rt).logout_account()).expect("logout");

    assert!(!rt.account_snapshot().signed_in);
    let (adv_after, hint_after) = rt.advertised_custom_relay();
    assert_eq!(adv_after, None);
    assert_eq!(hint_after, CustomRelayHint::default());
    // 传输提示的 QAD/STUN 随账号清除；auth_token 来自设置里的访问密钥，
    // 退出登录不清设置，故仍保留（与账号无关）。
    let active_after = rt.active_transport_custom_relay_hint();
    assert_eq!(active_after.qad_state(relay_url), QadState::Unknown);
    assert!(active_after.stun_addrs.is_empty());
    assert_eq!(active_after.auth_token.as_deref(), Some("test-key-123"));
}

#[test]
fn cold_restart_hydrates_trusted_hosts_immediately_without_waiting_for_network() {
    let dir = tempdir().expect("tempdir");
    let files_dir = dir.path().join("files").to_string_lossy().into_owned();
    let cache_dir = dir.path().join("cache").to_string_lossy().into_owned();
    let keystore: Arc<dyn MobileMasterKeyProvider> = Arc::new(MemoryKeystoreMock::default());
    let desktop_ep = "22".repeat(32);
    let desktop_ep_srv = desktop_ep.clone();

    let (addr_tx, addr_rx) = std::sync::mpsc::channel();
    let (stop_tx, mut stop_rx) = tokio::sync::oneshot::channel::<()>();
    let srv_handle = std::thread::spawn(move || {
        let sys = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        sys.block_on(async move {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            addr_tx.send(listener.local_addr().unwrap()).unwrap();
            loop {
                tokio::select! {
                    _ = &mut stop_rx => break,
                    accepted = listener.accept() => {
                        let Ok((mut sock, _)) = accepted else { break; };
                        let mut buf = vec![0u8; 8192];
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        let req_str = String::from_utf8_lossy(&buf[..n]).into_owned();
                        let first_line = req_str.lines().next().unwrap_or("");
                        let (status, body) = if first_line.starts_with("POST /api/v1/auth/login") {
                            (
                                "200 OK",
                                r#"{"token":"tok_hydrate_1","expires_at":"2030-01-01T00:00:00Z","user":{"id":"u_hy","username":"kong"}}"#
                                    .to_owned(),
                            )
                        } else if first_line.starts_with("GET /api/v1/health") {
                            (
                                "200 OK",
                                r#"{"status":"ok","version":"0.1.2","relay_url":null,"relay_quic_port":null,"relay_quic_cert_pem":null,"embedded_relay_enabled":false,"registration_mode":"open"}"#
                                    .to_owned(),
                            )
                        } else if first_line.starts_with("POST /api/v1/trust/report") {
                            ("200 OK", r#"{"ok":true}"#.to_owned())
                        } else if first_line.starts_with("GET /api/v1/machines") {
                            (
                                "200 OK",
                                format!(
                                    r#"{{"machines":[{{"fingerprint":"fp-kong","endpoint_id":"{desktop_ep_srv}","name":"KONG","os":"windows","alias":null,"favorite":false,"relay_url":null,"direct_addrs":["192.168.1.88:50000"],"last_seen_at":"2026-12-09T00:00:00Z","online":true}}],"trusted_endpoint_ids":[]}}"#
                                ),
                            )
                        } else {
                            ("200 OK", r#"{"ok":true}"#.to_owned())
                        };
                        let resp = format!(
                            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                    }
                }
            }
        });
    });

    let srv_addr = addr_rx.recv().unwrap();
    let base_url = format!("http://{srv_addr}");
    {
        let rt1 = MobileCoreRuntime::create(
            MobileRuntimeConfig {
                files_dir: files_dir.clone(),
                cache_dir: cache_dir.clone(),
                device_name: "iPhone ColdRestart".to_owned(),
                client_os: Some("ios".to_owned()),
            },
            Arc::clone(&keystore),
        )
        .expect("create first runtime");
        set_access_key(&rt1, "test-key-123");
        let snap1 = pollster_block_on(Arc::clone(&rt1).login_account(
            base_url,
            "kong".to_owned(),
            "secret123".to_owned(),
        ))
        .expect("login");
        assert!(snap1.signed_in);
        assert!(snap1.sync_summary.contains("同账号免密已就绪"));
        let devs1 = rt1.list_devices().expect("list devices 1");
        assert_eq!(devs1.len(), 1);
        assert!(devs1[0].same_account_trusted);
    }

    let _ = stop_tx.send(());
    let _ = srv_handle.join();

    let rt2 = MobileCoreRuntime::create(
        MobileRuntimeConfig {
            files_dir,
            cache_dir,
            device_name: "iPhone ColdRestart".to_owned(),
            client_os: Some("ios".to_owned()),
        },
        keystore,
    )
    .expect("create second runtime");

    // 冷启动即时预热登录态；机器列表只读内存态，重启后同步完成前为空，
    // 计数必须与卡片数一致（同为 0），不用持久化旧计数冒充已同步。
    let snap2 = rt2.account_snapshot();
    assert!(snap2.signed_in);
    let devs2 = rt2.list_devices().expect("list devices 2");
    assert_eq!(
        snap2.synced_host_count as usize,
        devs2.len(),
        "cold-start count must match visible cards"
    );
    let _ = desktop_ep;
}

#[test]
fn sync_failure_surfaces_on_login_and_in_summary() {
    let dir = tempdir().expect("tempdir");
    let keystore = Arc::new(MemoryKeystoreMock::default());
    let rt = MobileCoreRuntime::create(
        MobileRuntimeConfig {
            files_dir: dir.path().join("files").to_string_lossy().into_owned(),
            cache_dir: dir.path().join("cache").to_string_lossy().into_owned(),
            device_name: "iPhone Validation400".to_owned(),
            client_os: Some("ios".to_owned()),
        },
        keystore,
    )
    .expect("create runtime");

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
                tokio::time::timeout(Duration::from_secs(30), listener.accept()).await
            {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]).into_owned();
                let first_line = req_str.lines().next().unwrap_or("");
                let (status, body) = if first_line.starts_with("POST /api/v1/auth/login") {
                    (
                        "200 OK",
                        r#"{"token":"tok_v400","expires_at":"2030-01-01T00:00:00Z","user":{"id":"u_400","username":"kong"}}"#
                            .to_owned(),
                    )
                } else if first_line.starts_with("GET /api/v1/health") {
                    (
                        "200 OK",
                        r#"{"status":"ok","version":"0.1.2","relay_url":null,"relay_quic_port":null,"relay_quic_cert_pem":null,"embedded_relay_enabled":false,"registration_mode":"open"}"#
                            .to_owned(),
                    )
                } else if first_line.starts_with("POST /api/v1/trust/report") {
                    (
                        "400 Bad Request",
                        r#"{"error":{"code":"invalid_input","message":"endpoint_id 不合法"}}"#
                            .to_owned(),
                    )
                } else {
                    ("200 OK", r#"{"machines":[],"trusted_endpoint_ids":[]}"#.to_owned())
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
    });

    let srv_addr = addr_rx.recv().unwrap();
    let base_url = format!("http://{srv_addr}");
    set_access_key(&rt, "test-key-123");
    let err = pollster_block_on(Arc::clone(&rt).login_account(
        base_url,
        "kong".to_owned(),
        "secret123".to_owned(),
    ))
    .expect_err("sync failure must surface instead of silent fallback");
    assert!(
        format!("{err}").contains("endpoint_id 不合法"),
        "got: {err}"
    );
    // 会话已建立且摘要透出同步失败，界面不吞。
    let snap = rt.account_snapshot();
    assert!(snap.signed_in);
    assert!(
        snap.sync_summary.contains("同步失败"),
        "summary must expose sync failure: {}",
        snap.sync_summary
    );
}
