//! 二轮深度审计（Wave 4：`#85` / `#87`）`ControlRpcHub` 重连复位回归测试：
//! 断线自动重连或服务接管后，旧连接的 `closed` 闩锁与残留 `PeerCapabilitiesExt` 必须清除，
//! 新连接推入的扩展能力必须能被 `wait_peer_capabilities_ext` 正常等到。
//!
//! @author kongweiguang

use std::{sync::Arc, time::Duration};

use nndesk_mobile_core::runtime::control_rpc::ControlRpcHub;
use nndesk_protocol::{
    FEAT_CURSOR_PRESENTATION, FEAT_MOBILE_VIEWPORT_FIT, PeerCapabilitiesExtInfo,
};

#[tokio::test]
async fn p1_reconnect_resets_control_rpc_hub_closed_latch_and_stale_peer_capabilities() {
    let hub = Arc::new(ControlRpcHub::new());
    hub.on_peer_capabilities_ext(PeerCapabilitiesExtInfo {
        feature_bits: FEAT_MOBILE_VIEWPORT_FIT | FEAT_CURSOR_PRESENTATION,
        hw_encode: true,
        capture_backend: "DXGI".to_owned(),
    });

    // 模拟断线自动重连或 HostServiceTakeover 阶段旧连接关闭
    hub.fail_all("host service takeover");
    assert!(hub.is_closed());
    assert!(
        hub.wait_peer_capabilities_ext(Duration::from_millis(10))
            .await
            .is_none()
    );

    hub.reset_for_reconnect();
    assert!(!hub.is_closed());
    assert!(hub.remote_capabilities_ext().is_none());

    // 新连接控制泵随后推入 ServiceHost 的 PeerCapabilitiesExt 时，wait_peer_capabilities_ext 必须正常挂起等待并收到新值
    let hub_push = Arc::clone(&hub);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(15)).await;
        hub_push.on_peer_capabilities_ext(PeerCapabilitiesExtInfo {
            feature_bits: FEAT_CURSOR_PRESENTATION,
            hw_encode: false,
            capture_backend: "WGC".to_owned(),
        });
    });
    let fresh_ext = hub
        .wait_peer_capabilities_ext(Duration::from_millis(200))
        .await
        .expect("must await and receive fresh generation PeerCapabilitiesExt after reset");
    assert_eq!(fresh_ext.feature_bits, FEAT_CURSOR_PRESENTATION);
    assert!(!fresh_ext.supports(FEAT_MOBILE_VIEWPORT_FIT));
    assert_eq!(fresh_ext.capture_backend, "WGC");
}
