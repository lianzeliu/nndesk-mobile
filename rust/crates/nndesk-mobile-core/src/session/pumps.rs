//! 远控会话后台三平面数据泵（Plane 0 控制与剪贴板/光标、Plane 1 Opus 音频与 RTT 遥测、Plane 2 Annex-B 硬解视频流）
//! 及防抖门控 `RequestIdr` 自愈调度。
//!
//! @author kongweiguang

use std::{
    collections::{BTreeSet, VecDeque},
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use nndesk_application::{AppError, ViewerCursorCoordinator};
use nndesk_domain::{
    CursorCaptureMode, CursorPresentation, SessionGeneration, TransportPathKind, compute_rtt_stats,
};
use nndesk_protocol::{
    ClipboardPayload, ControlMessage, CursorBitmap, CursorPresentationUpdate, CursorShapeUpdate,
    CursorStateUpdate, CursorStreamScope, DatagramPacket, FEAT_CURSOR_PRESENTATION, IdrReason,
    PeerCapabilitiesExtInfo, SystemControlKind,
};
use tokio_util::sync::CancellationToken;

pub use crate::session::telemetry::{
    TelemetryExtFields, TelemetryMediaSample, build_telemetry_snapshot,
    build_telemetry_snapshot_with_ext, is_service_takeover_ack,
};
use crate::{
    session::{MobileRemoteSession, telemetry::refresh_session_telemetry},
    types::MobileCursorSnapshot,
};

/// 两次自动 `RequestIdr` 之间的最小节流窗口，避免弱网抖动时连续风暴刷爆关键帧。
const IDR_REQUEST_THROTTLE: Duration = Duration::from_millis(350);

/// 单个连接代次内共享的光标协调状态。控制泵负责协议状态，视频泵只推进帧门限，
/// 因而旧代次取消后不会把待迁移队列或形状缓存带入重连后的新泵。
#[derive(Debug)]
pub struct MobileCursorPumpState {
    coordinator: ViewerCursorCoordinator,
    generation: SessionGeneration,
    peer_capabilities: Option<PeerCapabilitiesExtInfo>,
    cancellation: Option<CancellationToken>,
    hold_overlay: bool,
    authoritative_displays: BTreeSet<u16>,
}

impl MobileCursorPumpState {
    /// 创建指定代次的空光标状态，并立即应用握手时已经得到的对端能力。
    pub fn new(
        generation: SessionGeneration,
        peer_capabilities: Option<PeerCapabilitiesExtInfo>,
    ) -> Self {
        let mut state = Self {
            coordinator: ViewerCursorCoordinator::new(),
            generation,
            peer_capabilities: None,
            cancellation: None,
            hold_overlay: false,
            authoritative_displays: BTreeSet::new(),
        };
        state.reset_for_connection(generation, peer_capabilities);
        state.hold_overlay = false;
        state
    }

    /// 重连使用保守初始态：在新代次确认前保持隐藏，避免旧视频帧与新回退箭头短暂叠加。
    pub fn new_for_reconnect(
        generation: SessionGeneration,
        peer_capabilities: Option<PeerCapabilitiesExtInfo>,
    ) -> Self {
        let mut state = Self::new(generation, peer_capabilities);
        state.hold_overlay = true;
        state
    }

    /// 清空跨连接状态；新代次必须重新确认呈现、可见性与形状，旧位图不得复用。
    pub fn reset_for_connection(
        &mut self,
        generation: SessionGeneration,
        peer_capabilities: Option<PeerCapabilitiesExtInfo>,
    ) {
        self.generation = generation;
        self.peer_capabilities = peer_capabilities.clone();
        self.hold_overlay = true;
        self.authoritative_displays.clear();
        self.coordinator.reset_for_connection(generation.0);
        self.configure_peer(peer_capabilities.as_ref());
    }

    /// 同代次刷新对端能力；只作废旧 Authority，保留协调器内已呈现帧水位。
    pub fn set_peer_capabilities(&mut self, ext: PeerCapabilitiesExtInfo) {
        let ownership_changed = self.peer_capabilities.as_ref().is_none_or(|previous| {
            previous.supports(FEAT_CURSOR_PRESENTATION) != ext.supports(FEAT_CURSOR_PRESENTATION)
                || previous.capture_backend != ext.capture_backend
        });
        if ownership_changed {
            self.hold_overlay = true;
            self.authoritative_displays.clear();
        }
        self.peer_capabilities = Some(ext.clone());
        // Wave 5A 的同代次刷新会清理旧 Ownership/形状，但保留 last_presented_frame_seq。
        // 绝不能在这里 reset_for_connection，否则首帧后的 presentation 会永久变成未来待提升。
        self.configure_peer(Some(&ext));
    }

    /// 将能力位与后端标签交给共享协调器，由它判断同代次刷新并保留帧水位。
    fn configure_peer(&mut self, ext: Option<&PeerCapabilitiesExtInfo>) {
        let supports_presentation = ext.is_some_and(|info| info.supports(FEAT_CURSOR_PRESENTATION));
        self.coordinator.set_peer_capabilities(
            supports_presentation,
            ext.map(|info| info.capture_backend.as_str()),
        );
    }

    /// 接受现代呈现迁移；只有协调器真正提交的 presentation epoch 才能释放重连保护。
    pub fn on_presentation_update(&mut self, update: CursorPresentationUpdate) -> Option<u16> {
        let display_id = cursor_stream_display_id(&update.stream);
        let accepted = self.coordinator.on_presentation_changed(update, None);
        if accepted {
            self.mark_confirmed_presentation(display_id);
        }
        accepted.then_some(display_id)
    }

    /// 接受现代光标状态；形状 ID 与位图统一由协调器的 confirmed epoch 读取。
    pub fn on_cursor_state(&mut self, update: CursorStateUpdate) -> Option<u16> {
        let display_id = cursor_stream_display_id(&update.stream);
        if self.coordinator.on_cursor_state(update) {
            if self.coordinator.remote_visibility(display_id).is_some() {
                self.authoritative_displays.insert(display_id);
            }
            Some(display_id)
        } else {
            None
        }
    }

    /// 接受旧版形状消息；现代对端混入旧消息时由协调器拒绝，避免双 Ownership。
    pub fn on_legacy_cursor_shape(&mut self, display_id: u16, shape: CursorShapeUpdate) -> bool {
        if self.coordinator.on_legacy_cursor_shape(display_id, shape) {
            self.authoritative_displays.insert(display_id);
            true
        } else {
            false
        }
    }

    /// 记录已实际呈现的帧，并由协调器在同一把锁内推进水位与到期迁移。
    pub fn on_frame_presented(&mut self, display_id: u16, presented_frame_seq: u64) -> bool {
        let changed = self
            .coordinator
            .on_frame_presented(display_id, presented_frame_seq);
        if changed {
            self.authoritative_displays.insert(display_id);
        }
        // 即使本次没有状态翻转，已提交的 modern epoch 也是独立的权威证据。
        self.mark_confirmed_presentation(display_id);
        changed
    }

    /// 以 Wave 4A 的确认识别替代语义 diff；默认 Excluded + NativeLocal 也能确认为权威。
    fn mark_confirmed_presentation(&mut self, display_id: u16) {
        if self
            .coordinator
            .confirmed_presentation_epoch(display_id)
            .is_some()
        {
            self.authoritative_displays.insert(display_id);
        }
    }

    /// 返回当前代次，供回调发送前拒绝迟到的旧泵状态。
    pub fn generation(&self) -> SessionGeneration {
        self.generation
    }

    /// 绑定当前泵的取消令牌，重连时拒绝已经失效的旧代次回调。
    fn bind_cancellation(&mut self, cancel: CancellationToken) {
        self.cancellation = Some(cancel);
    }

    /// 在快照锁内读取取消状态，避免跨 FFI 回调持锁或等待异步任务。
    fn is_cancelled(&self) -> bool {
        self.cancellation
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
    }

    /// 将协调器状态归一化为既有 UniFFI 光标回调，embedded/hidden 统一映射为不可见。
    pub fn snapshot(&self, display_id: u16) -> MobileCursorSnapshot {
        let presentation_confirmed = self
            .coordinator
            .confirmed_presentation_epoch(display_id)
            .is_some();
        if self.hold_overlay
            && !presentation_confirmed
            && !self.authoritative_displays.contains(&display_id)
        {
            return MobileCursorSnapshot::hidden();
        }
        // modern 对端在首个 presentation epoch 前使用 Excluded 默认态；
        // 后端标签仍需传给共享协调器，用于检测同代次能力变化。
        let capture_mode = if !presentation_confirmed
            && self
                .peer_capabilities
                .as_ref()
                .is_some_and(|info| info.supports(FEAT_CURSOR_PRESENTATION))
        {
            CursorCaptureMode::Excluded
        } else {
            self.coordinator.effective_capture_mode(display_id)
        };
        // 移动状态锁排除了并发写入，两次只读调用必然取自同一个 confirmed epoch。
        let shape_id = self.coordinator.confirmed_shape_id(display_id).unwrap_or(0);
        let shape = self.coordinator.current_shape(display_id);
        cursor_snapshot(
            capture_mode,
            self.coordinator.confirmed_presentation(display_id),
            self.coordinator.remote_visibility(display_id),
            shape_id,
            shape.as_deref(),
        )
    }
}

/// 将协议流 Scope 映射到移动端单视口使用的显示器槽位。
fn cursor_stream_display_id(stream: &CursorStreamScope) -> u16 {
    match stream {
        CursorStreamScope::Display { display_id, .. } => *display_id,
        CursorStreamScope::AppWindow { stream_slot, .. } => *stream_slot,
    }
}

/// 在既有 FFI 字段内表达单一 Ownership，嵌入和隐藏共用不可见快照而不新增字段。
fn cursor_snapshot(
    capture_mode: CursorCaptureMode,
    presentation: CursorPresentation,
    remote_visible: Option<bool>,
    shape_id: u64,
    shape: Option<&CursorBitmap>,
) -> MobileCursorSnapshot {
    // 视频内嵌与明确 Hidden 由呈现所有权抑制叠加；只有 Separate 的远端可见性才是权威隐藏信号。
    // Excluded + NativeLocal 表示使用本地指针，旧端或异常观察中的 visible=false 不得误藏回退箭头。
    let embedded_ownership = capture_mode == CursorCaptureMode::Embedded
        || presentation == CursorPresentation::EmbeddedVideo;
    let explicitly_hidden = presentation == CursorPresentation::Hidden
        || (capture_mode == CursorCaptureMode::Separate && remote_visible == Some(false));
    if embedded_ownership || explicitly_hidden {
        return MobileCursorSnapshot::hidden();
    }

    let visible = if capture_mode == CursorCaptureMode::Separate {
        remote_visible.unwrap_or(true)
    } else {
        true
    };
    let Some(shape) = shape else {
        return if visible {
            MobileCursorSnapshot::fallback()
        } else {
            MobileCursorSnapshot::hidden()
        };
    };
    MobileCursorSnapshot {
        shape_id: shape_id as i64,
        visible,
        width: i32::from(shape.width),
        height: i32::from(shape.height),
        hotspot_x: i32::from(shape.hotspot_x),
        hotspot_y: i32::from(shape.hotspot_y),
        rgba_pixels: shape.rgba_pixels.clone(),
    }
}

/// 启动指定会话代次的 Plane 0 / Plane 1 / Plane 2 并发接收与遥测心跳泵。
pub(crate) fn spawn_session_pumps(
    session: &Arc<MobileRemoteSession>,
    generation: SessionGeneration,
    cancel: CancellationToken,
) {
    let peer_capabilities = session
        .orchestrator
        .remote_capabilities_ext()
        .or_else(|| session.rpc_hub.remote_capabilities_ext());
    spawn_session_pumps_with_cursor_state(
        session,
        generation,
        cancel,
        MobileCursorPumpState::new(generation, peer_capabilities),
    );
}

/// 使用调用方显式创建的全新光标代次启动三平面泵，重连路径借此清空旧形状缓存。
pub(crate) fn spawn_session_pumps_with_cursor_state(
    session: &Arc<MobileRemoteSession>,
    generation: SessionGeneration,
    cancel: CancellationToken,
    cursor_state: MobileCursorPumpState,
) {
    let Some(transport) = session.orchestrator.active_transport() else {
        return;
    };
    let cursor_state = Arc::new(Mutex::new(cursor_state));
    cursor_state
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .bind_cancellation(cancel.clone());
    if let Some(display_id) = session.orchestrator.snapshot().active_display_id {
        emit_cursor_snapshot(session, &cursor_state, display_id);
    }
    let handle = session.runtime.tokio_rt.handle();

    let s_ctrl = Arc::clone(session);
    let t_ctrl = Arc::clone(&transport);
    let c_ctrl = cancel.child_token();
    let cursor_ctrl = Arc::clone(&cursor_state);
    handle.spawn(async move {
        run_control_pump(s_ctrl, t_ctrl, generation, c_ctrl, cursor_ctrl).await;
    });

    let s_dgram = Arc::clone(session);
    let t_dgram = Arc::clone(&transport);
    let c_dgram = cancel.child_token();
    handle.spawn(async move {
        run_datagram_and_ping_pump(s_dgram, t_dgram, generation, c_dgram).await;
    });

    let s_vid = Arc::clone(session);
    let t_vid = transport;
    let c_vid = cancel;
    handle.spawn(async move {
        run_video_pump(s_vid, t_vid, c_vid, generation, cursor_state).await;
    });
}

/// 只向当前代次的活动显示器推送光标，禁止旧泵或非活动屏幕覆盖手机上的光标状态。
fn emit_cursor_snapshot(
    session: &Arc<MobileRemoteSession>,
    cursor_state: &Arc<Mutex<MobileCursorPumpState>>,
    display_id: u16,
) {
    let core = session.orchestrator.snapshot();
    if core.active_display_id.unwrap_or(0) != display_id {
        return;
    }
    let snapshot = {
        let state = cursor_state.lock().unwrap_or_else(|p| p.into_inner());
        if state.generation() != core.generation || state.is_cancelled() {
            return;
        }
        state.snapshot(display_id)
    };
    session.listener.on_cursor_updated(snapshot);
}

/// 拓扑与能力更新共用活动显示器入口，避免各分支分别猜测显示器 ID。
fn emit_active_cursor_snapshot(
    session: &Arc<MobileRemoteSession>,
    cursor_state: &Arc<Mutex<MobileCursorPumpState>>,
) {
    let display_id = session
        .orchestrator
        .snapshot()
        .active_display_id
        .unwrap_or(0);
    emit_cursor_snapshot(session, cursor_state, display_id);
}

async fn run_control_pump(
    session: Arc<MobileRemoteSession>,
    transport: Arc<dyn nndesk_application::ports::transport::PeerTransport>,
    generation: SessionGeneration,
    cancel: CancellationToken,
    cursor_state: Arc<Mutex<MobileCursorPumpState>>,
) {
    loop {
        let inbound = tokio::select! {
            _ = cancel.cancelled() => break,
            msg = transport.recv_control() => msg,
        };
        match inbound {
            Ok(Some(ControlMessage::SessionClosing { reason })) => {
                session.on_remote_session_closing(generation, reason).await;
                break;
            }
            Ok(Some(msg)) => {
                handle_inbound_control(&session, &transport, generation, msg, &cursor_state).await;
            }
            Ok(None) => {
                session
                    .on_transport_dropped(generation, "远端已关闭控制连接")
                    .await;
                break;
            }
            Err(err)
                if crate::runtime::lightweight_pool::is_skippable_unknown_control_error(&err) =>
            {
                tracing::warn!("远控会话控制流跳过高版本未知控制消息：{err}");
            }
            Err(err) => {
                session
                    .on_transport_dropped(generation, &format!("控制通道中断：{err}"))
                    .await;
                break;
            }
        }
    }
}

/// 将升级信令交给收到它的连接，避免重连后推进另一条连接的状态机。
async fn handle_inbound_control(
    session: &Arc<MobileRemoteSession>,
    transport: &Arc<dyn nndesk_application::ports::transport::PeerTransport>,
    generation: SessionGeneration,
    msg: ControlMessage,
    cursor_state: &Arc<Mutex<MobileCursorPumpState>>,
) {
    match msg {
        ControlMessage::P2pUpgradeSignal(msg) => transport.handle_p2p_upgrade_signal(msg),
        ControlMessage::DisplayTopology(displays) => {
            let action = session.with_adaptive(|state| state.on_topology(&displays));
            let _ = session.orchestrator.update_displays(generation, displays);
            if matches!(
                action,
                crate::session::adaptive::AdaptiveTopologyAction::SwitchTo(_)
            ) {
                session.media_engine.notify_display_switching();
            }
            session.run_adaptive_topology_action(action).await;
            session.emit_snapshot_changed();
            emit_active_cursor_snapshot(session, cursor_state);
        }
        ControlMessage::NegotiateStream(negotiated) => {
            let width = negotiated.width as i32;
            let height = negotiated.height as i32;
            let cursor_display_id = negotiated.display_id;
            let display_id = i32::from(cursor_display_id);
            session.media_engine.update_stream_params(
                negotiated.selected_codec,
                negotiated.width,
                negotiated.height,
            );
            let _ = session
                .orchestrator
                .update_negotiated(generation, negotiated);
            session
                .listener
                .on_video_size_changed(display_id, width, height);
            session.emit_snapshot_changed();
            emit_cursor_snapshot(session, cursor_state, cursor_display_id);
        }
        ControlMessage::HostInfo {
            host_os,
            host_name,
            capabilities,
        } => {
            let _ = session.orchestrator.update_remote_host_info(
                generation,
                host_os,
                Some(host_name),
                capabilities,
            );
            session.emit_snapshot_changed();
        }
        ControlMessage::CursorShape(cursor) => {
            let display_id = session
                .orchestrator
                .snapshot()
                .active_display_id
                .unwrap_or(0);
            let accepted = cursor_state
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .on_legacy_cursor_shape(display_id, cursor);
            if accepted {
                emit_cursor_snapshot(session, cursor_state, display_id);
            }
        }
        ControlMessage::CursorPresentationChanged(update) => {
            let display_id = cursor_state
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .on_presentation_update(update);
            if let Some(display_id) = display_id {
                emit_cursor_snapshot(session, cursor_state, display_id);
            }
        }
        ControlMessage::CursorState(update) => {
            let display_id = cursor_state
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .on_cursor_state(update);
            if let Some(display_id) = display_id {
                emit_cursor_snapshot(session, cursor_state, display_id);
            }
        }
        ControlMessage::ClipboardUpdate(ClipboardPayload::Text(text)) => {
            session.listener.on_remote_clipboard_text(text);
        }
        ControlMessage::PeerCapabilitiesExt {
            feature_bits,
            hw_encode,
            capture_backend,
        } => {
            let first_time = session.rpc_hub.remote_capabilities_ext().is_none();
            let ext = PeerCapabilitiesExtInfo {
                feature_bits,
                hw_encode,
                capture_backend,
            };
            cursor_state
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .set_peer_capabilities(ext.clone());
            session.runtime.lightweight_pool.record_peer_tier(
                &session.target_endpoint(),
                crate::runtime::control_rpc::PeerProtocolTier::ConfirmedV3(ext.clone()),
            );
            session.rpc_hub.on_peer_capabilities_ext(ext.clone());
            let _ = session
                .orchestrator
                .update_remote_capabilities_ext(generation, ext);
            emit_active_cursor_snapshot(session, cursor_state);
            if first_time {
                let _ = session
                    .orchestrator
                    .send_peer_capabilities_ext(
                        crate::runtime::control_rpc::mobile_viewer_capabilities_ext(),
                    )
                    .await;
            }
            refresh_session_telemetry(session, transport, generation);
            session.emit_snapshot_changed();
        }
        ControlMessage::MobileViewportFitAck {
            active,
            user_overridden,
            detail,
        } => {
            session.on_mobile_viewport_fit_ack(active, user_overridden, detail.clone());
            // 用户主动关闭自适应或一键还原全部窗口时，被控端返回 `active=false, user_overridden=false`，
            // 属于正常成功回执，不应伪装为失败告警弹红框。
            let fit_enabled = session
                .mirror
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .window_fit
                .enabled;
            let accepted = !user_overridden && (active || !fit_enabled);
            session.listener.on_system_control_ack(
                "MobileViewportFit".to_owned(),
                accepted,
                detail,
            );
            session.emit_snapshot_changed();
        }
        ControlMessage::SystemControlAck {
            action,
            accepted,
            detail,
        } => {
            if !accepted
                && matches!(
                    action,
                    SystemControlKind::VirtualDisplay | SystemControlKind::AttachVirtualDisplay
                )
                && session.with_adaptive(|state| state.on_attach_rejected())
            {
                session.emit_snapshot_changed();
            }
            if is_service_takeover_ack(action, accepted, detail.as_deref()) {
                session.arm_service_takeover_deadline();
            }
            session
                .listener
                .on_system_control_ack(format!("{action:?}"), accepted, detail);
        }
        ControlMessage::Ping { seq, client_ts_us } => {
            let _ = transport
                .send_control(&ControlMessage::Pong {
                    seq,
                    client_ts_us,
                    host_rx_us: now_unix_micros(),
                })
                .await;
        }
        _ => {}
    }
}

/// 前台 Android + Wi-Fi + DirectLan 下 `TelemetryPing` 的上行保活节拍（200ms / 5Hz）。
///
/// 背景：Android 手机在无上行流量约 0.2–0.5s 后进入 Wi-Fi PS/Doze，而 PC→手机的下行包
/// 只在 AP 的 DTIM 缓存，不会让射频退出省电。2026-12-20 同一局域网实测空闲手机 ICMP：
/// vivo `最短 1ms / 最长 1096ms / 80% 丢包`；手机以 5Hz（200ms 间隔）持续上行后，
/// vivo 恢复为 `2–6ms / 0% 丢包`。因此 200ms 有同设备实测依据，不在无数据支撑的
/// Relay / 蜂窝 / iOS / 后台场景把上行放大到 20Hz。
const FAST_TELEMETRY_PING_PERIOD: Duration = Duration::from_millis(200);
/// 非前台（Surface 未挂载）、非 Wi-Fi、无实测依据路径以及 iOS 维持原版 1s 节拍。
const SLOW_TELEMETRY_PING_PERIOD: Duration = Duration::from_secs(1);
/// 遥测快照与 16 样本历史抖动维持独立的 1s 聚合，与上行保活节拍解耦。
const TELEMETRY_REFRESH_PERIOD: Duration = Duration::from_secs(1);
const RTT_HISTORY_CAPACITY: usize = 16;

/// 判断当前会话是否启用 200ms 上行保活。
///
/// 仅 Android 前台（渲染 Surface 已绑定）、Wi-Fi 局域网直连时启用；Relay / DirectWan /
/// 蜂窝 / iOS / 后台一律维持 1s，避免未实测路径的功耗与转发成本。
fn use_fast_telemetry_keepalive(
    session: &MobileRemoteSession,
    transport: &dyn nndesk_application::ports::transport::PeerTransport,
) -> bool {
    session.runtime.client_os.eq_ignore_ascii_case("android")
        && session.media_engine.is_surface_attached()
        && transport.stats().path_kind == TransportPathKind::DirectLan
}

/// 有界发送/回包表：只接受本人发出且未被确认的 `TelemetryPong`，过滤重复、未知与过期回包。
#[derive(Default)]
struct TelemetryPingTracker {
    sent: VecDeque<(u64, Instant)>,
    latest_seq: u64,
}

impl TelemetryPingTracker {
    const MAX_PENDING: usize = 8;

    fn next_seq(&mut self) -> u64 {
        self.latest_seq = self.latest_seq.wrapping_add(1);
        self.latest_seq
    }

    fn record_sent(&mut self, seq: u64) {
        if self.sent.len() >= Self::MAX_PENDING {
            self.sent.pop_front();
        }
        self.sent.push_back((seq, Instant::now()));
    }

    /// 已发送且未确认则返回 RTT 毫秒；重复/未知/过期回包返回 `None`。
    fn confirm(&mut self, seq: u64, client_ts_us: u64) -> Option<u32> {
        let pos = self.sent.iter().position(|(s, _)| *s == seq)?;
        let (_, sent_at) = self.sent.remove(pos)?;
        // 客户端时间戳须与本地发送时刻一致（允许 1ms 时钟取整误差），杜绝旧包混入。
        let local_us = duration_to_micros(sent_at.elapsed());
        if client_ts_us.abs_diff(local_us) > 1_000 {
            return None;
        }
        Some((local_us / 1_000).min(u32::MAX as u64) as u32)
    }

    fn clear(&mut self) {
        self.sent.clear();
    }
}

fn duration_to_micros(d: Duration) -> u64 {
    d.as_micros().min(u64::MAX as u128) as u64
}

/// 以本地 `Instant` 计算回包 RTT，对系统时钟跳变免疫。
fn rtt_from_elapsed(elapsed: Duration) -> u32 {
    (elapsed.as_millis().min(u32::MAX as u128)) as u32
}

async fn run_datagram_and_ping_pump(
    session: Arc<MobileRemoteSession>,
    transport: Arc<dyn nndesk_application::ports::transport::PeerTransport>,
    generation: SessionGeneration,
    cancel: CancellationToken,
) {
    let mut slow_ticker = tokio::time::interval(SLOW_TELEMETRY_PING_PERIOD);
    slow_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut fast_ticker = tokio::time::interval(FAST_TELEMETRY_PING_PERIOD);
    fast_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    fast_ticker.tick().await; // 跳过首次立即 tick，与 slow_ticker 对齐
    let mut refresh_ticker = tokio::time::interval(TELEMETRY_REFRESH_PERIOD);
    refresh_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    let mut tracker = TelemetryPingTracker::default();
    // HUD 3 样本中位数：单次 Wi-Fi 脉冲不直接跳上 UI。
    let mut hud_rtt = [0u32; 3];
    let mut hud_len = 0usize;
    let mut hud_idx = 0usize;
    // 16s 历史队列只在 1s 节拍采样，保持原版 jitter 统计语义。
    let mut history_rtt = VecDeque::with_capacity(RTT_HISTORY_CAPACITY);
    let mut pending_history: Option<u32> = None;
    let mut last_path_kind = transport.stats().path_kind;

    loop {
        while let Some(mic_pkt) = session.media_engine.audio().pop_outbound_mic_datagram() {
            let _ = transport.send_datagram(&mic_pkt).await;
        }
        tokio::select! {
            _ = cancel.cancelled() => break,
            _ = session.media_engine.audio().mic_outbound_notify().notified() => {
                while let Some(mic_pkt) = session.media_engine.audio().pop_outbound_mic_datagram() {
                    let _ = transport.send_datagram(&mic_pkt).await;
                }
            }
            _ = refresh_ticker.tick() => {
                if let Some(rtt_ms) = pending_history.take() {
                    if history_rtt.len() >= RTT_HISTORY_CAPACITY {
                        history_rtt.pop_front();
                    }
                    history_rtt.push_back(rtt_ms);
                    let slices: Vec<u32> = history_rtt.iter().copied().collect();
                    let jitter = compute_rtt_stats(&slices).jitter_ms;
                    session.latest_jitter_ms.store(jitter, Ordering::Relaxed);
                }
                refresh_session_telemetry(&session, &transport, generation);
            }
            _ = slow_ticker.tick(), if !use_fast_telemetry_keepalive(&session, transport.as_ref()) => {
                let ts = now_unix_micros();
                let seq = tracker.next_seq();
                if transport.send_datagram(&DatagramPacket::TelemetryPing { seq, client_ts_us: ts }).await.is_ok() {
                    tracker.record_sent(seq);
                }
            }
            _ = fast_ticker.tick(), if use_fast_telemetry_keepalive(&session, transport.as_ref()) => {
                let ts = now_unix_micros();
                let seq = tracker.next_seq();
                if transport.send_datagram(&DatagramPacket::TelemetryPing { seq, client_ts_us: ts }).await.is_ok() {
                    tracker.record_sent(seq);
                }
            }
            dgram = transport.recv_datagram() => {
                match dgram {
                    Ok(Some(DatagramPacket::OpusAudio { seq, channels, frame_ms, payload, .. })) => {
                        session.media_engine.audio().push_opus_packet(seq, channels, frame_ms, &payload);
                    }
                    Ok(Some(DatagramPacket::TelemetryPong { seq, client_ts_us, host_encode_us, .. })) => {
                        // 路径切换/重连后清理旧采样状态，避免跨路径统计污染。
                        let path_kind = transport.stats().path_kind;
                        if path_kind != last_path_kind {
                            tracker.clear();
                            hud_len = 0;
                            hud_idx = 0;
                            history_rtt.clear();
                            pending_history = None;
                            last_path_kind = path_kind;
                        }
                        let Some(rtt_ms) = tracker.confirm(seq, client_ts_us) else {
                            continue;
                        };
                        hud_rtt[hud_idx] = rtt_ms;
                        hud_idx = (hud_idx + 1) % hud_rtt.len();
                        if hud_len < hud_rtt.len() {
                            hud_len += 1;
                        }
                        let display_rtt_ms = median_rtt_ms(&hud_rtt[..hud_len], rtt_ms);
                        session.latest_rtt_ms.store(display_rtt_ms, Ordering::Relaxed);
                        // 1s 内多次回包只保留最新样本，历史队列仍按 1Hz 推进。
                        pending_history = Some(rtt_ms);
                        if host_encode_us > 0 {
                            session.latest_encode_us.store(host_encode_us, Ordering::Relaxed);
                        }
                    }
                    Ok(Some(_)) => {}
                    // 单包协议解码失败只跳过该包（与桌面端一致）：旧实现直接 break，
                    // 音频与遥测泵永久死亡，表现为连上没声音/断流后声音不恢复。
                    Err(AppError::Protocol(_)) => {}
                    Ok(None) | Err(_) => break,
                }
            }
        }
    }
}

/// 判断给定 `IdrReason` 是否属于必须豁免 `IDR_REQUEST_THROTTLE` 立即下发的紧急恢复事件
///（如前后台切换重绑 `Surface` 的 `DecoderReset`、切换显示器的 `DisplaySwitch` 与手动刷新）。
pub fn should_bypass_idr_throttle(reason: IdrReason) -> bool {
    matches!(
        reason,
        IdrReason::DecoderReset | IdrReason::DisplaySwitch | IdrReason::ManualRefresh
    )
}

/// 统一执行带紧急豁免与未发送回填保护的 `RequestIdr` 门控判决（纯函数可测核心）。
pub fn try_acquire_idr_dispatch(
    reason: IdrReason,
    last_sent_at: &mut Option<Instant>,
    now: Instant,
) -> bool {
    if should_bypass_idr_throttle(reason)
        || last_sent_at
            .is_none_or(|prev| now.saturating_duration_since(prev) >= IDR_REQUEST_THROTTLE)
    {
        *last_sent_at = Some(now);
        true
    } else {
        false
    }
}

async fn run_video_pump(
    session: Arc<MobileRemoteSession>,
    transport: Arc<dyn nndesk_application::ports::transport::PeerTransport>,
    cancel: CancellationToken,
    generation: SessionGeneration,
    cursor_state: Arc<Mutex<MobileCursorPumpState>>,
) {
    let mut last_idr_req_at: Option<Instant> = None;
    let mut fps_window_start = Instant::now();
    let mut frames_in_window = 0u32;
    let mut bytes_in_window = 0u64;
    let mut rendered_frame_rx = session.media_engine.subscribe_rendered_frames();

    loop {
        let next_frame = tokio::select! {
            _ = cancel.cancelled() => break,
            _ = session.media_engine.idr_notify().notified() => {
                if let Some(urgent_reason) = session.media_engine.take_pending_idr() {
                    if try_acquire_idr_dispatch(urgent_reason, &mut last_idr_req_at, Instant::now())
                    {
                        let active_id = session.orchestrator.snapshot().active_display_id.unwrap_or(0);
                        if session
                            .orchestrator
                            .request_idr_for_display(active_id, urgent_reason)
                            .await
                            .is_err()
                        {
                            session.media_engine.restore_pending_idr(urgent_reason);
                        }
                    } else {
                        session.media_engine.restore_pending_idr(urgent_reason);
                    }
                }
                continue;
            }
            rendered = rendered_frame_rx.recv() => {
                match rendered {
                    Ok(identity) => {
                        let surface_is_current = identity.surface_generation.is_none_or(|surface| {
                            session.media_engine.sink_generation() == surface
                        });
                        if identity.generation == generation.0
                            && surface_is_current
                            && session.orchestrator.snapshot().generation == generation
                        {
                            let presentation_changed = cursor_state
                                .lock()
                                .unwrap_or_else(|p| p.into_inner())
                                .on_frame_presented(identity.display_id, identity.frame_seq);
                            if presentation_changed {
                                emit_cursor_snapshot(&session, &cursor_state, identity.display_id);
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
                continue;
            }
            frame = transport.recv_video_frame() => frame,
        };
        let frame = match next_frame {
            Ok(Some(f)) => f,
            Ok(None) | Err(_) => break,
        };
        let header = frame.header;
        let payload = frame.payload;

        if header.encode_time_us > 0 {
            session
                .latest_encode_us
                .store(header.encode_time_us, Ordering::Relaxed);
        }

        let outcome = session
            .media_engine
            .push_video_frame_for_generation(&header, &payload, generation);
        session
            .latest_decode_us
            .store(outcome.decode_time_us, Ordering::Relaxed);

        if let Some((w, h)) = outcome.format_changed_size {
            session.listener.on_video_size_changed(
                i32::from(header.display_id),
                w as i32,
                h as i32,
            );
        }

        let candidate_idr = outcome
            .need_idr
            .or_else(|| session.media_engine.take_pending_idr());
        if let Some(reason) = candidate_idr {
            if try_acquire_idr_dispatch(reason, &mut last_idr_req_at, Instant::now()) {
                if session
                    .orchestrator
                    .request_idr_for_display(header.display_id, reason)
                    .await
                    .is_err()
                {
                    session.media_engine.restore_pending_idr(reason);
                }
            } else {
                session.media_engine.restore_pending_idr(reason);
            }
        }

        frames_in_window += 1;
        bytes_in_window += payload.len() as u64;
        let elapsed = fps_window_start.elapsed();
        if elapsed >= Duration::from_millis(950) {
            let secs = elapsed.as_secs_f32().max(0.001);
            let fps = frames_in_window as f32 / secs;
            let kbps = ((bytes_in_window as f32 * 8.0) / 1000.0 / secs) as u32;
            session
                .latest_fps_x10
                .store((fps * 10.0) as u32, Ordering::Relaxed);
            session.latest_bitrate_kbps.store(kbps, Ordering::Relaxed);
            frames_in_window = 0;
            bytes_in_window = 0;
            fps_window_start = Instant::now();
            // 仅更新原子遥测指标，由 `run_datagram_and_ping_pump` 的单一 1s 节拍统一聚合推送快照，
            // 消除 0.95s 与 1.0s 双定时器交错导致的重复 UniFFI 快照与 SwiftUI 冗余重绘。
        }
    }
}

fn now_unix_micros() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}

/// 返回最近 RTT 样本的中位数；样本不足时取单值或均值。
fn median_rtt_ms(samples: &[u32], fallback: u32) -> u32 {
    match samples {
        [] => fallback,
        [only] => *only,
        [a, b] => u32::midpoint(*a, *b),
        _ => {
            let mut sorted = [samples[0], samples[1], samples[2]];
            sorted.sort_unstable();
            sorted[1]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        FAST_TELEMETRY_PING_PERIOD, RTT_HISTORY_CAPACITY, SLOW_TELEMETRY_PING_PERIOD,
        TelemetryPingTracker, median_rtt_ms, rtt_from_elapsed,
    };
    use std::time::Duration;

    #[test]
    fn median_uses_single_value_when_one_sample() {
        assert_eq!(median_rtt_ms(&[7], 0), 7);
    }

    #[test]
    fn median_averages_two_samples() {
        assert_eq!(median_rtt_ms(&[4, 8], 0), 6);
    }

    #[test]
    fn median_ignores_single_spike() {
        assert_eq!(median_rtt_ms(&[3, 180, 4], 0), 4);
    }

    #[test]
    fn median_does_not_overflow_on_extreme_samples() {
        assert_eq!(median_rtt_ms(&[u32::MAX, u32::MAX - 1], 0), u32::MAX - 1);
    }

    #[test]
    fn keepalive_periods_match_measured_and_legacy() {
        assert_eq!(FAST_TELEMETRY_PING_PERIOD, Duration::from_millis(200));
        assert_eq!(SLOW_TELEMETRY_PING_PERIOD, Duration::from_secs(1));
        assert_eq!(RTT_HISTORY_CAPACITY, 16);
    }

    #[test]
    fn rtt_elapsed_is_clamped() {
        assert_eq!(rtt_from_elapsed(Duration::from_millis(37)), 37);
        assert_eq!(rtt_from_elapsed(Duration::from_secs(u64::MAX)), u32::MAX);
    }

    #[test]
    fn tracker_accepts_only_pending_matching_seq() {
        let mut tracker = TelemetryPingTracker::default();
        let seq = tracker.next_seq();
        tracker.record_sent(seq);
        let sent_us = tracker.sent[0]
            .1
            .elapsed()
            .as_micros()
            .min(u64::MAX as u128) as u64;
        assert!(tracker.confirm(seq, sent_us).is_some());
        assert!(tracker.confirm(seq, sent_us).is_none()); // 重复回包被丢弃
        assert!(tracker.confirm(seq.wrapping_add(9), sent_us).is_none());
    }

    #[test]
    fn tracker_bounds_pending_and_clears_on_path_switch() {
        let mut tracker = TelemetryPingTracker::default();
        for _ in 0..20 {
            let seq = tracker.next_seq();
            tracker.record_sent(seq);
        }
        assert_eq!(tracker.sent.len(), TelemetryPingTracker::MAX_PENDING);
        tracker.clear();
        assert!(tracker.sent.is_empty());
    }
}
