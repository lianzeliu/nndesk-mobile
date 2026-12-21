//! 设备自定义 ID（alias）透传回归测试：服务端设备列表返回的 `alias`
//! 必须一路带到卡片 DTO，否则手机端设备列表只显示电脑名、不显示 ID。

use chrono::Utc;
use nndesk_domain::{Device, DeviceOs, EndpointIdentity};
use nndesk_mobile_core::{
    MobileDeviceItem,
    server_client::{MobileServerClient, ServerDevicesEnvelope},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

/// 服务端 `GET /api/v1/devices` 响应里的 `alias` 字段不能被 DTO 丢弃，
/// 旧服务端不返回该字段时应为 `None` 而不是解析失败。
#[test]
fn server_device_dto_keeps_alias() {
    let env: ServerDevicesEnvelope = serde_json::from_str(
        r#"{"devices":[
            {"endpoint_id":"ep-a","name":"厂里","os":"windows","alias":"666","online":true},
            {"endpoint_id":"ep-b","name":"家里","os":"windows","online":false}
        ]}"#,
    )
    .unwrap();
    assert_eq!(env.devices[0].alias.as_deref(), Some("666"));
    assert_eq!(env.devices[1].alias, None);
}

/// 经真实 HTTP 拉取设备列表时 alias 同样保留（防字段改名/信封结构漂移）。
#[tokio::test]
async fn list_host_devices_parses_alias() {
    let body = r#"{"devices":[{"endpoint_id":"ep-a","name":"厂里","os":"windows","alias":"888","online":true}]}"#;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 8192];
        let _ = sock.read(&mut buf).await;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = sock.write_all(resp.as_bytes()).await;
    });
    let client = MobileServerClient::new(&[]).unwrap();
    let env = client
        .list_host_devices(&format!("http://{addr}"), "token")
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!(env.devices[0].alias.as_deref(), Some("888"));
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
