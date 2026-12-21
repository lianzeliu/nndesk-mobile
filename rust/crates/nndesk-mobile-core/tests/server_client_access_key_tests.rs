//! 访问密钥请求头回归测试：登录、设备注册、设备解绑都必须带 `X-Access-Key`。
//!
//! 背景：登录走 `send_json` 带头，但登录后同步的设备注册（及退出解绑）曾绕过
//! `send_json` 直接发请求、不带密钥头，服务端按缺密钥拒绝，错误显示在登录表单下。

use nndesk_mobile_core::server_client::{MobileServerClient, RegisterControllerRequest};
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
fn login_register_and_delete_requests_all_carry_access_key() {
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

        // 登录后同步的设备注册（曾绕过 send_json 不带头）
        let (base, cap) = capture_server("200 OK", "{}").await;
        client
            .register_controller_device(
                &base,
                "tok",
                &RegisterControllerRequest {
                    endpoint_id: "11223344556677889900aabbccddeeff".to_owned(),
                    name: "iPhone".to_owned(),
                    os: "ios".to_owned(),
                    role: "controller".to_owned(),
                    relay_url: None,
                    direct_addrs: Vec::new(),
                },
            )
            .await
            .expect("register controller");
        assert_access_key_header(&cap.await.unwrap(), "设备注册");

        // 退出解绑（同样曾绕过 send_json）
        let (base, cap) = capture_server("204 No Content", "").await;
        client
            .delete_device(&base, "tok", "11223344556677889900aabbccddeeff")
            .await
            .expect("delete device");
        assert_access_key_header(&cap.await.unwrap(), "设备解绑");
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
            r#"{"endpoint_id":"abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstuvwxyz23","name":"pc","os":"windows","relay_url":"http://zeliu.goip.de:21116","direct_addrs":[],"online":true}"#,
        )
        .await;
        let dto = client.resolve_alias(&base, "666").await.expect("resolve");
        assert_eq!(dto.name, "pc");
        assert!(dto.online);
        let raw = cap.await.unwrap();
        assert!(raw.contains("/api/v1/resolve/666"), "请求路径不对：\n{raw}");
        assert_access_key_header(&raw, "resolve");
    });
}
