//! 访问密钥请求头回归测试：登录、信任上报/撤销、机器列表/PATCH/DELETE、resolve
//! 都必须带 `X-Access-Key`，且路径/请求体符合新同步协议。

use nndesk_mobile_core::server_client::{MachinePatch, MobileServerClient};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

/// 起一次性 HTTP 服务，捕获请求原文并回给定响应，返回 (base_url, 捕获任务)。
async fn capture_server(
    status_line: &'static str,
    body: &'static str,
) -> (String, tokio::task::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 8192];
        let n = sock.read(&mut buf).await.unwrap_or(0);
        let raw = String::from_utf8_lossy(&buf[..n]).into_owned();
        let resp = format!(
            "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = sock.write_all(resp.as_bytes()).await;
        raw
    });
    (format!("http://{addr}"), handle)
}

fn assert_access_key_header(raw: &str, what: &str) {
    let lower = raw.to_ascii_lowercase();
    assert!(
        lower.contains("x-access-key: test-key-123"),
        "{what} 请求未带 X-Access-Key 头，原文：\n{raw}"
    );
}

#[test]
fn login_trust_and_machine_requests_all_carry_access_key() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let client = MobileServerClient::new(&[]).expect("client");
        client.set_access_key(Some("test-key-123".to_owned()));

        // 登录（send_json 路径）
        let (base, cap) = capture_server(
            "200 OK",
            r#"{"token":"tok","expires_at":"2999-01-01T00:00:00Z","user":{"id":"1","username":"zeliu"}}"#,
        )
        .await;
        client
            .login_account(&base, "zeliu", "pw")
            .await
            .expect("login");
        assert_access_key_header(&cap.await.unwrap(), "登录");

        // 登录后信任上报（手机不注册设备行）
        let (base, cap) = capture_server("200 OK", "{}").await;
        client
            .report_trust(&base, "tok", "11223344556677889900aabbccddeeff")
            .await
            .expect("report trust");
        let raw = cap.await.unwrap();
        assert!(raw.starts_with("POST /api/v1/trust/report"), "路径不对：\n{raw}");
        assert!(
            raw.contains(r#""endpoint_id":"11223344556677889900aabbccddeeff""#),
            "trust/report 请求体不对：\n{raw}"
        );
        assert_access_key_header(&raw, "信任上报");

        // 机器列表只读拉取
        let (base, cap) = capture_server(
            "200 OK",
            r#"{"machines":[],"trusted_endpoint_ids":[]}"#,
        )
        .await;
        client.list_machines(&base, "tok").await.expect("list machines");
        let raw = cap.await.unwrap();
        assert!(raw.starts_with("GET /api/v1/machines"), "路径不对：\n{raw}");
        assert_access_key_header(&raw, "机器列表");

        // 改名/收藏 PATCH 按指纹
        let (base, cap) = capture_server("200 OK", "{}").await;
        client
            .patch_machine(
                &base,
                "tok",
                "fp-1",
                &MachinePatch {
                    name: Some("厂里".to_owned()),
                    favorite: Some(true),
                    ..Default::default()
                },
            )
            .await
            .expect("patch machine");
        let raw = cap.await.unwrap();
        assert!(raw.starts_with("PATCH /api/v1/machines/fp-1"), "路径不对：\n{raw}");
        assert!(raw.contains(r#""favorite":true"#), "PATCH 请求体不对：\n{raw}");
        assert_access_key_header(&raw, "机器 PATCH");

        // 真删机器 DELETE 按指纹
        let (base, cap) = capture_server("204 No Content", "").await;
        client
            .delete_machine(&base, "tok", "fp-1")
            .await
            .expect("delete machine");
        let raw = cap.await.unwrap();
        assert!(raw.starts_with("DELETE /api/v1/machines/fp-1"), "路径不对：\n{raw}");
        assert_access_key_header(&raw, "机器 DELETE");

        // 退出撤销信任
        let (base, cap) = capture_server("204 No Content", "").await;
        client
            .delete_trust(&base, "tok", "11223344556677889900aabbccddeeff")
            .await
            .expect("delete trust");
        let raw = cap.await.unwrap();
        assert!(
            raw.starts_with("DELETE /api/v1/trust/11223344556677889900aabbccddeeff"),
            "路径不对：\n{raw}"
        );
        assert_access_key_header(&raw, "信任撤销");
    });
}

#[test]
fn resolve_alias_request_carries_access_key_and_parses_endpoint() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let client = MobileServerClient::new(&[]).expect("client");
        client.set_access_key(Some("test-key-123".to_owned()));
        let (base, cap) = capture_server(
            "200 OK",
            r#"{"alias":"666","endpoint_id":"abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstuvwxyz23","name":"pc","os":"windows","relay_url":"http://zeliu.goip.de:21116","direct_addrs":["192.168.1.50:9999"],"online":true,"last_seen_at":"2026-12-23T00:00:00Z"}"#,
        )
        .await;
        let dto = client.resolve_alias(&base, "666").await.expect("resolve");
        assert_eq!(dto.name, "pc");
        assert_eq!(dto.alias.as_deref(), Some("666"));
        assert_eq!(dto.direct_addrs, vec!["192.168.1.50:9999".to_owned()]);
        assert!(dto.online);
        let raw = cap.await.unwrap();
        assert!(raw.contains("/api/v1/resolve/666"), "请求路径不对：\n{raw}");
        assert_access_key_header(&raw, "resolve");
    });
}
