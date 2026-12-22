//! Mobile Core 新能力导出集成测试：
//! 1. `MobileTelemetry` 扩展字段（`remote_addr`、`local_addr`、`jitter_ms`、`tx_bitrate_kbps`、`host_hw_encode`）；
//! 2. 原物理屏免驱动「单窗就地自适应」`MobileWindowFitState`（开关、`A-/100%/A+` 步进与归零、宿主机拖拽让权、重连重同步与退场强制还原）。
//!
//! @author kongweiguang

use nndesk_application::ports::transport::PeerConnectionStats;
use nndesk_domain::{TransportPathKind, VideoCodecKind};
use nndesk_mobile_core::session::{
    pumps::{TelemetryExtFields, TelemetryMediaSample, build_telemetry_snapshot_with_ext},
    viewport_fit::MobileWindowFitState,
};

/// 使用非默认升级阶段和诊断，防止遥测映射悄悄丢弃传输层状态。
#[test]
fn telemetry_snapshot_with_ext_populates_addresses_jitter_tx_bitrate_and_host_hw_encode() {
    let stats = PeerConnectionStats {
        path_kind: TransportPathKind::DirectLan,
        p2p_upgrade_phase: nndesk_domain::P2pUpgradePhase::UpgradedDirect,
        p2p_diagnostics: "连通性检查失败".to_owned(),
        rtt_ms: 4,
        packet_loss_pct: 0.1,
        tx_bitrate_kbps: 380,
        rx_bitrate_kbps: 8_500,
        remote_addr: Some("192.168.31.88".to_owned()),
    };
    let sample = TelemetryMediaSample {
        rtt_ms: 3,
        encode_us: 1_800,
        decode_us: 1_200,
        fps: 60.0,
        bitrate_kbps: 8_400,
        video_meta: (2400, 1080, Some(VideoCodecKind::Hevc), true),
    };
    let snap = build_telemetry_snapshot_with_ext(
        &stats,
        sample,
        TelemetryExtFields {
            local_addr: Some("192.168.31.12".to_owned()),
            jitter_ms: 2,
            host_hw_encode: Some(true),
            capture_backend: Some("DXGI".to_owned()),
        },
    );
    assert_eq!(snap.remote_addr.as_deref(), Some("192.168.31.88"));
    assert_eq!(snap.p2p_upgrade_phase, stats.p2p_upgrade_phase);
    assert_eq!(snap.p2p_diagnostics, stats.p2p_diagnostics);
    assert_eq!(snap.local_addr.as_deref(), Some("192.168.31.12"));
    assert_eq!(snap.jitter_ms, 2);
    assert_eq!(snap.tx_bitrate_kbps, 380);
    assert_eq!(snap.host_hw_encode, Some(true));
    assert_eq!(snap.capture_backend.as_deref(), Some("DXGI"));
}

#[test]
fn mobile_window_fit_state_handles_font_zoom_reset_override_and_teardown() {
    let mut state = MobileWindowFitState::default();
    let on_params = state.apply_toggle(true, 844, 390, 300, false);
    assert!(on_params.enabled);
    assert_eq!(on_params.canvas_width_pt, 844);
    assert_eq!(on_params.device_pixel_ratio_x100, 300);
    assert!(!on_params.force_restore_all);

    let zoom_up_1 = state.apply_font_zoom_delta(1);
    assert_eq!(zoom_up_1.font_zoom_delta, 1);
    let zoom_up_2 = state.apply_font_zoom_delta(2);
    assert_eq!(zoom_up_2.font_zoom_delta, 2);
    assert_eq!(state.font_zoom_steps, 3);

    // 点击 `100%`（delta == 0）自动下发 -3 精确抵消还原
    let zoom_reset = state.apply_font_zoom_delta(0);
    assert_eq!(zoom_reset.font_zoom_delta, -3);
    assert_eq!(state.font_zoom_steps, 0);

    // 正常受控期间重连会产出重同步请求
    assert!(state.reconnect_resync_params().is_some());

    // 宿主机前有人手动拖拽窗口（user_overridden = true）：自动让出几何控制权，重连不再强行改窗
    state.on_ack(true, true, Some("宿主机已手动调整窗口".to_owned()));
    assert!(state.user_overridden);
    assert!(state.reconnect_resync_params().is_none());

    // 退场或一键还原发送 force_restore_all = true 并清空状态
    let teardown = state
        .take_teardown_restore_params()
        .expect("must emit teardown restore when window fit was active");
    assert!(!teardown.enabled);
    assert!(teardown.force_restore_all);
    assert!(!state.enabled && !state.active && state.font_zoom_steps == 0);
    assert!(state.take_teardown_restore_params().is_none());
}

#[test]
fn window_fit_ack_rejection_and_timeout_roll_back_enabled() {
    let mut state = MobileWindowFitState::default();
    state.apply_toggle(true, 844, 390, 200, false);
    assert!(state.enabled && state.awaiting_ack);
    // 拒绝 ack（active=false、非手动覆盖、无 detail）：回滚并给默认提示。
    assert!(state.on_ack(false, false, None));
    assert!(!state.enabled && !state.active);
    assert!(state.detail.as_deref().is_some_and(|d| !d.is_empty()));

    state.apply_toggle(true, 844, 390, 200, false);
    let seq = state.ack_seq;
    assert!(!state.on_ack_timeout(seq.wrapping_add(1)));
    assert!(state.enabled);
    assert!(state.on_ack_timeout(seq));
    assert!(!state.enabled && !state.awaiting_ack);

    // 手动覆盖不回滚开关。
    state.apply_toggle(true, 844, 390, 200, false);
    assert!(!state.on_ack(false, true, None));
    assert!(state.enabled && state.user_overridden);
}
