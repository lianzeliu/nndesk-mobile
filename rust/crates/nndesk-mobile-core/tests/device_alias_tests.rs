//! 设备自定义 ID（alias）透传回归测试：服务端机器列表/resolve 返回的 `alias`
//! 必须一路带到卡片 DTO，否则手机端设备列表只显示电脑名、不显示 ID。

use chrono::Utc;
use nndesk_domain::{Device, DeviceOs, EndpointIdentity};
use nndesk_mobile_core::{
    MobileDeviceItem,
    server_client::{MobileServerClient, ServerMachinesEnvelope},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

/// 服务端 `GET /api/v1/machines` 响应里的 `alias` 字段不能被 DTO 丢弃，
/// 无 alias 时应为 `None`；单台 DTO 异常只跳过该台，不整表变空。
#[test]
fn server_machine_dto_keeps_alias_and_skips_broken_row() {
    let env = ServerMachinesEnvelope::parse(
        br#"{"machines":[
            {"fingerprint":"fp-a","endpoint_id":"ep-a","name":"a","os":"windows","alias":"666","online":true},
            "broken-row",
            {"fingerprint":"fp-b","endpoint_id":"ep-b","name":"b","os":"windows","online":false}
        ],"trusted_endpoint_ids":["ep-a"]}"#,
    )
    .unwrap();
    assert_eq!(env.machines.len(), 2);
    assert_eq!(env.skipped, 1);
    assert_eq!(env.machines[0].alias.as_deref(), Some("666"));
    assert_eq!(env.machines[1].alias, None);
    assert_eq!(env.trusted_endpoint_ids, vec!["ep-a".to_owned()]);
}

/// 经真实 HTTP 拉取机器列表时 alias 同样保留（防字段改名/信封结构漂移）。
#[tokio::test]
async fn list_machines_parses_alias() {
    let body = r#"{"machines":[{"fingerprint":"fp-a","endpoint_id":"ep-a","name":"a","os":"windows","alias":"888","online":true}],"trusted_endpoint_ids":[]}"#;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 8192];
        let n = sock.read(&mut buf).await.unwrap_or(0);
        let req = String::from_utf8_lossy(&buf[..n]).into_owned();
        assert!(req.starts_with("GET /api/v1/machines"), "路径不对：{req}");
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = sock.write_all(resp.as_bytes()).await;
    });
    let client = MobileServerClient::new(&[]).unwrap();
    let env = client
        .list_machines(&format!("http://{addr}"), "token")
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!(env.machines[0].alias.as_deref(), Some("888"));
}

/// 卡片 DTO 从领域设备带出自定义 ID；空白 ID 归一为 `None` 不显示。
#[test]
fn device_item_carries_custom_alias() {
    let ep = EndpointIdentity::parse("a".repeat(52)).unwrap();
    let mut device = Device::new("厂里".to_owned(), ep, DeviceOs::Windows, Utc::now()).unwrap();
    device.custom_alias = Some("666".to_owned());
    let item = MobileDeviceItem::from_domain(&device, None, true);
    assert_eq!(item.custom_alias.as_deref(), Some("666"));

    device.custom_alias = Some("  ".to_owned());
    let item = MobileDeviceItem::from_domain(&device, None, true);
    assert_eq!(item.custom_alias, None);
}
