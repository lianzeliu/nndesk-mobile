//! `MobileCoreRuntime` 组合根安全存储、纯主控入站阻断、自建服账号同步
//! （信任上报 + 机器列表只读、PATCH/DELETE 回写、注销撤信任顺序）外置集成测试。
//!
//! @author kongweiguang

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use nndesk_application::ports::transport::{RelayPolicy, TransportEndpoint};
use nndesk_mobile_core::{
    MobileCoreRuntime, MobileInteractionMode, MobileMasterKeyProvider, MobileQualityPreset,
    MobileRelayMode, MobileRuntimeConfig, MobileSettings, MobileThemeMode,
    runtime::{
        helpers::{
            merge_and_prioritize_direct_addrs, resolve_effective_relay_policy_and_hint,
            urls_contain_relay,
        },
        lightweight_pool::build_viewer_only_endpoint_config,
    },
};
use nndesk_transport::{CustomRelayHint, IrohTransportEndpoint};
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

#[test]
fn viewer_only_endpoint_config_strictly_disables_incoming_connections() {
    let cfg = build_viewer_only_endpoint_config(
        [7u8; 32],
        RelayPolicy::Disabled,
        CustomRelayHint::default(),
        Some("test-key-123".to_owned()),
    );
    assert!(
        !cfg.accept_incoming,
        "mobile endpoint must never accept incoming host connections"
    );
    assert_eq!(
        cfg.relay_auth_token.as_deref(),
        Some("test-key-123"),
        "saved access key must be carried as relay auth_token"
    );
    let blank = build_viewer_only_endpoint_config(
        [7u8; 32],
        RelayPolicy::Disabled,
        CustomRelayHint::default(),
        Some("  ".to_owned()),
    );
    assert_eq!(blank.relay_auth_token, None);
}

#[test]
fn runtime_persists_ed25519_identity_and_settings_with_keystore_provider() {
    let dir = tempdir().expect("tempdir");
    let keystore = Arc::new(MemoryKeystoreMock::default());
    let cfg = MobileRuntimeConfig {
        files_dir: dir.path().join("files").to_string_lossy().into_owned(),
        cache_dir: dir.path().join("cache").to_string_lossy().into_owned(),
        device_name: "Pixel 8 Pro".to_owned(),
        client_os: Some("android".to_owned()),
    };

    let rt1 = MobileCoreRuntime::create(cfg.clone(), keystore.clone()).expect("create rt1");
    let ep1 = rt1.local_endpoint_id();
    assert!(ep1.len() >= 32);
    assert_eq!(keystore.load_master_key().map(|k| k.len()), Some(32));

    let updated = Arc::clone(&rt1)
        .save_settings(MobileSettings {
            device_name: "Kong Pixel".to_owned(),
            theme_mode: MobileThemeMode::Dark,
            default_interaction_mode: MobileInteractionMode::DirectTouch,
            default_quality_preset: MobileQualityPreset::Ultra,
            default_target_fps: 90,
            default_landscape: true,
            audio_enabled: true,
            clipboard_sync_enabled: true,
            auto_read_clipboard_assist: true,
            relay_mode: MobileRelayMode::CustomServer,
            custom_relay_urls: Vec::new(),
            access_key: String::new(),
        })
        .expect("save settings");
    assert_eq!(updated.device_name, "Kong Pixel");
    assert_eq!(updated.theme_mode, MobileThemeMode::Dark);
    assert_eq!(
        updated.default_interaction_mode,
        MobileInteractionMode::DirectTouch
    );
    assert_eq!(updated.default_target_fps, 90);
    drop(rt1);

    // 二次冷启动必须恢复完全一致的节点公钥身份与设置偏好
    let rt2 = MobileCoreRuntime::create(cfg, keystore).expect("reopen rt2");
    assert_eq!(rt2.local_endpoint_id(), ep1);
    let loaded = rt2.load_settings();
    assert_eq!(loaded.device_name, "Kong Pixel");
    assert_eq!(loaded.default_quality_preset, MobileQualityPreset::Ultra);
}

fn set_access_key(rt: &Arc<MobileCoreRuntime>, key: &str) {
    let mut settings = rt.load_settings();
    settings.access_key = key.to_owned();
    Arc::clone(rt)
        .save_settings(settings)
        .expect("save access key");
}

#[test]
fn account_sync_reports_trust_lists_all_machines_and_revokes_on_logout() {
    let dir = tempdir().expect("tempdir");
    let keystore = Arc::new(MemoryKeystoreMock::default());
    let rt = MobileCoreRuntime::create(
        MobileRuntimeConfig {
            files_dir: dir.path().join("files").to_string_lossy().into_owned(),
            cache_dir: dir.path().join("cache").to_string_lossy().into_owned(),
            device_name: "Pixel 8".to_owned(),
            client_os: Some("android".to_owned()),
        },
        keystore,
    )
    .expect("create runtime");
    set_access_key(&rt, "test-key-123");
    let mobile_ep = rt.local_endpoint_id();
    let desktop_ep = "99887766554433221100ffeeddccbbaa99887766554433221100ffeeddccbbaa";
    let second_ep = "11223344556677889900aabbccddeeff11223344556677889900aabbccddeeff";
    let third_ep = "ffeeddccbbaa00998877665544332211ffeeddccbbaa00998877665544332211";

    let call_log: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let log_ref = Arc::clone(&call_log);
    let mobile_ep_srv = mobile_ep.clone();
    let fail_machines = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let fail_machines_srv = Arc::clone(&fail_machines);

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

                let (status, body) = if first_line.starts_with("POST /api/v1/auth/login") {
                    (
                        "200 OK",
                        r#"{"token":"tok_test_1","expires_at":"2030-01-01T00:00:00Z","user":{"id":"u1","username":"kong"}}"#
                            .to_owned(),
                    )
                } else if first_line.starts_with("GET /api/v1/health") {
                    (
                        "200 OK",
                        r#"{"status":"ok","version":"0.2.0","relay_url":null,"embedded_relay_enabled":false,"registration_mode":"open"}"#
                            .to_owned(),
                    )
                } else if first_line.starts_with("POST /api/v1/trust/report") {
                    assert!(
                        req_str.contains(&format!(r#""endpoint_id":"{mobile_ep_srv}""#)),
                        "trust/report must carry own endpoint: {req_str}"
                    );
                    ("200 OK", r#"{"ok":true}"#.to_owned())
                } else if first_line.starts_with("GET /api/v1/machines") {
                    if fail_machines_srv.load(std::sync::atomic::Ordering::SeqCst) {
                        (
                            "500 Internal Server Error",
                            r#"{"error":{"code":"internal","message":"机器列表暂时不可用"}}"#
                                .to_owned(),
                        )
                    } else {
                        // 3 台全显示不按 os 过滤；混入坏 DTO 与缺指纹行只跳过单台。
                        (
                            "200 OK",
                            format!(
                                r#"{{"machines":[{{"fingerprint":"fp-desktop","endpoint_id":"{desktop_ep}","name":"Studio-PC","os":"windows","alias":"666","favorite":true,"wol_mac":"AA:BB:CC:DD:EE:FF","wol_broadcast":"192.168.1.255","relay_url":null,"direct_addrs":["192.168.1.50:9999"],"latency_ms":5,"last_seen_at":"2026-12-05T00:00:00Z","online":true}},{{"fingerprint":"fp-second","endpoint_id":"{second_ep}","name":"家里","os":"windows","alias":"888","favorite":false,"relay_url":null,"direct_addrs":[],"online":false}},"broken-row",{{"endpoint_id":"{third_ep}","name":"缺指纹","os":"windows","online":true}},{{"fingerprint":"fp-third","endpoint_id":"{third_ep}","name":"温州","os":"android","alias":null,"favorite":false,"relay_url":null,"direct_addrs":[],"online":true}}],"trusted_endpoint_ids":["{mobile_ep_srv}"]}}"#
                            ),
                        )
                    }
                } else {
                    ("200 OK", r#"{"ok":true}"#.to_owned())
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

    let snap = pollster_block_on(Arc::clone(&rt).login_account(
        base_url,
        "kong".to_owned(),
        "secret123".to_owned(),
    ))
    .expect("login account");
    assert!(snap.signed_in);
    assert_eq!(snap.synced_host_count, 3, "3 machines must all show");

    let devices = rt.list_devices().expect("list devices");
    assert_eq!(devices.len(), 3, "count must match cards");
    let desktop = devices
        .iter()
        .find(|d| d.endpoint_id == desktop_ep)
        .expect("desktop machine");
    assert!(desktop.same_account_trusted);
    assert_eq!(desktop.custom_alias.as_deref(), Some("666"));
    assert_eq!(desktop.lan_addresses, vec!["192.168.1.50:9999".to_owned()]);

    // 同步卡改名/收藏走 PATCH 按指纹，成功才更新卡片。
    let renamed = pollster_block_on(
        Arc::clone(&rt).rename_device(desktop.device_id.clone(), "厂里".to_owned()),
    )
    .expect("rename synced machine");
    assert_eq!(renamed.name, "厂里");
    let unfaved =
        pollster_block_on(Arc::clone(&rt).set_device_favorite(desktop.device_id.clone(), false))
            .expect("favorite synced machine");
    assert!(!unfaved.favorite);

    // 同步卡删除走 DELETE 真删，计数随卡片一起减。
    let second = devices
        .iter()
        .find(|d| d.endpoint_id == second_ep)
        .expect("second machine")
        .clone();
    assert!(
        pollster_block_on(Arc::clone(&rt).delete_device(second.device_id.clone()))
            .expect("delete synced machine")
    );
    assert_eq!(rt.list_devices().expect("list after delete").len(), 2);
    assert_eq!(rt.account_snapshot().synced_host_count, 2);

    // 同步失败上抛且摘要透出，旧列表保留不假装空表。
    fail_machines.store(true, std::sync::atomic::Ordering::SeqCst);
    let err = pollster_block_on(Arc::clone(&rt).sync_account_devices())
        .expect_err("sync failure must surface");
    assert!(
        format!("{err}").contains("机器列表暂时不可用"),
        "got: {err}"
    );
    assert!(
        rt.account_snapshot().sync_summary.contains("同步失败"),
        "summary must expose sync failure: {}",
        rt.account_snapshot().sync_summary
    );
    assert_eq!(rt.list_devices().expect("list after failed sync").len(), 2);
    fail_machines.store(false, std::sync::atomic::Ordering::SeqCst);

    pollster_block_on(Arc::clone(&rt).logout_account()).expect("logout");
    let calls = call_log.lock().unwrap().clone();
    assert!(
        !calls.iter().any(|l| l.contains("/devices/register")),
        "phone must not register a device row: {calls:?}"
    );
    let trust_idx = calls
        .iter()
        .position(|l| l.starts_with("POST /api/v1/trust/report"))
        .expect("must report trust");
    let machines_idx = calls
        .iter()
        .position(|l| l.starts_with("GET /api/v1/machines"))
        .expect("must list machines");
    assert!(
        trust_idx < machines_idx,
        "trust/report must precede machines"
    );
    assert!(
        calls
            .iter()
            .any(|l| l.starts_with("PATCH /api/v1/machines/fp-desktop")),
        "rename/favorite must PATCH by fingerprint: {calls:?}"
    );
    assert!(
        calls
            .iter()
            .any(|l| l.starts_with("DELETE /api/v1/machines/fp-second")),
        "delete must DELETE by fingerprint: {calls:?}"
    );
    let del_idx = calls
        .iter()
        .position(|l| l.starts_with(&format!("DELETE /api/v1/trust/{mobile_ep}")))
        .expect("must delete trust before logout");
    let logout_idx = calls
        .iter()
        .position(|l| l.starts_with("POST /api/v1/auth/logout"))
        .expect("must call POST logout");
    assert!(
        del_idx < logout_idx,
        "DELETE trust must precede token logout"
    );

    let reject_err = pollster_block_on(async {
        let hub = nndesk_mobile_core::runtime::lightweight_pool::MobileTransportHub::bind_initial(
            [9u8; 32],
            RelayPolicy::Disabled,
            CustomRelayHint::default(),
            None,
        )
        .await
        .expect("bind hub");
        let res = hub.accept().await;
        let _ = hub
            .shutdown(std::time::Instant::now() + Duration::from_secs(1))
            .await;
        res
    });
    assert!(reject_err.is_err());
    let _ = IrohTransportEndpoint::bind;
}

fn pollster_block_on<F: std::future::Future>(fut: F) -> F::Output {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(fut)
}

/// 即使携带 STUN 端口，也只能把提示交给匹配通告的中继。
#[test]
fn effective_relay_policy_only_attaches_hint_when_custom_urls_match_advertised_relay() {
    let adv_url = "https://relay.example.internal:3340/".to_owned();
    let mut adv_hint = CustomRelayHint::from_stun_ports(Some(&adv_url), Some([3478, 3479]));
    adv_hint.extra_root_certs_der = vec![vec![0x30, 0x82, 0x01, 0x0A]];
    adv_hint.set_qad_configured(&adv_url, "relay.example.internal", 7842);

    assert!(urls_contain_relay(
        &["https://RELAY.example.internal:3340".to_owned()],
        &adv_url
    ));
    assert!(!urls_contain_relay(
        &["https://other-relay.example.com".to_owned()],
        &adv_url
    ));

    // 1. 用户自定义列表包含自建服中继（忽略大小写与末尾斜杠）时必须携带 QAD 端口与证书固定提示
    let (matched_policy, matched_hint) = resolve_effective_relay_policy_and_hint(
        RelayPolicy::Custom(vec![
            "https://backup.example.net".to_owned(),
            "https://RELAY.EXAMPLE.INTERNAL:3340".to_owned(),
        ]),
        Some(adv_url.clone()),
        adv_hint.clone(),
    );
    assert!(matches!(matched_policy, RelayPolicy::Custom(ref u) if u.len() == 2));
    assert_eq!(matched_hint, adv_hint);

    // 2. 用户自定义列表不包含自建服中继时绝不附加自建服证书/QAD 端口提示，防止污染第三方中继
    let (unmatched_policy, unmatched_hint) = resolve_effective_relay_policy_and_hint(
        RelayPolicy::Custom(vec!["https://thirdparty.relay.org".to_owned()]),
        Some(adv_url.clone()),
        adv_hint.clone(),
    );
    assert_eq!(
        unmatched_policy,
        RelayPolicy::Custom(vec!["https://thirdparty.relay.org".to_owned()])
    );
    assert_eq!(unmatched_hint, CustomRelayHint::default());

    // Disabled 模式清空提示
    let (disabled_policy, disabled_hint) =
        resolve_effective_relay_policy_and_hint(RelayPolicy::Disabled, Some(adv_url), adv_hint);
    assert_eq!(disabled_policy, RelayPolicy::Disabled);
    assert_eq!(disabled_hint, CustomRelayHint::default());
}

#[test]
fn resolve_peer_direct_addrs_prioritizes_lan_ahead_of_stale_wan() {
    let ticket_addrs = vec![
        "203.0.113.45:40001".to_owned(),
        "10.0.0.15:40002".to_owned(),
    ];
    let cloud_addrs = vec![
        "198.51.100.9:49999".to_owned(),
        "192.168.50.22:51000".to_owned(),
        "172.16.8.4:40003".to_owned(),
    ];

    let ordered = merge_and_prioritize_direct_addrs(&[&ticket_addrs, &cloud_addrs]);
    assert_eq!(
        ordered,
        vec![
            "10.0.0.15:40002".to_owned(),
            "192.168.50.22:51000".to_owned(),
            "172.16.8.4:40003".to_owned(),
            "203.0.113.45:40001".to_owned(),
            "198.51.100.9:49999".to_owned(),
        ]
    );
}

/// 重启后仍须取得健康接口通告的 STUN 地址和轮换后的 QAD 端口。
#[test]
fn refreshed_health_qad_metadata_persists_to_vault_across_sync() {
    let dir = tempdir().expect("tempdir");
    let keystore = Arc::new(MemoryKeystoreMock::default());
    let cfg = MobileRuntimeConfig {
        files_dir: dir.path().join("files").to_string_lossy().into_owned(),
        cache_dir: dir.path().join("cache").to_string_lossy().into_owned(),
        device_name: "Pixel QAD".to_owned(),
        client_os: Some("android".to_owned()),
    };
    let rt = MobileCoreRuntime::create(cfg.clone(), keystore.clone()).expect("create rt");
    set_access_key(&rt, "test-key-123");
    let mobile_ep = rt.local_endpoint_id();

    let health_port = Arc::new(std::sync::atomic::AtomicU16::new(7842));
    let health_port_srv = Arc::clone(&health_port);
    let mobile_ep_srv = mobile_ep.clone();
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
                let qad_port = health_port_srv.load(std::sync::atomic::Ordering::SeqCst);

                let body = if first_line.starts_with("POST /api/v1/auth/login") {
                    r#"{"token":"tok_qad","expires_at":"2030-01-01T00:00:00Z","user":{"id":"u_qad","username":"kong"}}"#
                        .to_owned()
                } else if first_line.starts_with("GET /api/v1/health") {
                    format!(
                        r#"{{"status":"ok","version":"0.2.0","relay_url":"http://127.0.0.1:3340","relay_quic_port":{qad_port},"relay_stun_ports":[3478,3479],"relay_quic_cert_pem":null,"embedded_relay_enabled":true,"registration_mode":"open"}}"#
                    )
                } else if first_line.starts_with("GET /api/v1/auth/me") {
                    r#"{"id":"u_qad","username":"kong"}"#.to_owned()
                } else if first_line.starts_with("POST /api/v1/trust/report") {
                    let _ = &mobile_ep_srv;
                    r#"{"ok":true}"#.to_owned()
                } else if first_line.starts_with("GET /api/v1/machines") {
                    r#"{"machines":[],"trusted_endpoint_ids":[]}"#.to_owned()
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

    let srv_addr = addr_rx.recv().unwrap();
    let base_url = format!("http://{srv_addr}");

    let snap1 = pollster_block_on(Arc::clone(&rt).login_account(
        base_url,
        "kong".to_owned(),
        "secret123".to_owned(),
    ))
    .expect("login");
    assert_eq!(snap1.relay_quic_port, Some(7842));

    // 模拟服务端轮换 QAD 端口后执行同步：新端口必须持久化回 Vault，供重启冷启动直接加载
    health_port.store(7999, std::sync::atomic::Ordering::SeqCst);
    let _ = pollster_block_on(Arc::clone(&rt).sync_account_devices()).expect("sync devices");
    assert_eq!(rt.account_snapshot().relay_quic_port, Some(7999));
    drop(rt);

    // 冷启动重建 Runtime 并等待后台恢复读取 Vault（即便仅读取 Vault 缓存也必须看到 7999）
    let rt2 = MobileCoreRuntime::create(cfg, keystore).expect("reopen rt2");
    for _ in 0..30 {
        if rt2.account_snapshot().relay_quic_port == Some(7999) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(rt2.account_snapshot().relay_quic_port, Some(7999));
    assert_eq!(
        rt2.advertised_custom_relay().1.stun_addrs,
        [3478, 3479].map(|port| std::net::SocketAddr::from(([127, 0, 0, 1], port)))
    );
}
