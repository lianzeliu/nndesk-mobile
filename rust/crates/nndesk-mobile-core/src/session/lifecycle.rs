//! 远控会话生命周期内聚实现：安全媒体句柄表、非阻塞输入发送泵、快照镜像聚合、退场修饰键释放与自适应虚拟屏清理。
//! 重连与服务接管状态机拆入同级 `reconnect.rs`，保持单文件 <= 500 行。
//!
//! @author kongweiguang

use std::{
    collections::BTreeMap,
    sync::{
        Arc, LazyLock, RwLock, Weak,
        atomic::{AtomicI64, Ordering},
    },
    time::Duration,
};

use nndesk_application::{
    ShutdownDeadline, ViewerConnectRequest, ViewerSessionOrchestrator,
    ports::transport::PeerTransport,
};
use nndesk_domain::{EndpointIdentity, SessionPhase};
use nndesk_protocol::{ControlMessage, ReliableInputEvent, RemotePowerAction};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub use super::reconnect::{SERVICE_TAKEOVER_PENDING_TTL, is_service_takeover_deadline_active};
use crate::{
    error::MobileError,
    media::SessionMediaEngine,
    session::{
        MobileRemoteSession, adaptive::AdaptiveDisplayState, viewport_fit::MobileWindowFitState,
    },
    types::{
        MobileCursorSnapshot, MobileDeviceOs, MobileDisplayItem, MobileHostCapabilities,
        MobileInteractionMode, MobileQualityPreset, MobileSessionPhase, MobileSessionSnapshot,
        MobileTelemetry, MobileTransportPath, format_codec_label, is_full_control,
    },
};

pub(crate) static NEXT_SESSION_HANDLE: AtomicI64 = AtomicI64::new(1);
pub(crate) static SESSION_MEDIA_REGISTRY: LazyLock<
    RwLock<BTreeMap<i64, Weak<SessionMediaEngine>>>,
> = LazyLock::new(|| RwLock::new(BTreeMap::new()));

/// 在全局弱引用注册表中登记会话媒体引擎并返回单调递增正整数句柄。
pub fn register_session_media_engine(engine: &Arc<SessionMediaEngine>) -> i64 {
    let handle = NEXT_SESSION_HANDLE.fetch_add(1, Ordering::Relaxed);
    SESSION_MEDIA_REGISTRY
        .write()
        .unwrap_or_else(|p| p.into_inner())
        .insert(handle, Arc::downgrade(engine));
    handle
}

/// 从全局弱引用注册表移除指定会话媒体句柄。
pub fn unregister_session_media_engine(handle: i64) {
    SESSION_MEDIA_REGISTRY
        .write()
        .unwrap_or_else(|p| p.into_inner())
        .remove(&handle);
}

/// 根据整数句柄从全局弱引用表安全查找会话媒体引擎（绝不裸指针强转，免疫悬垂指针 UAF）。
pub fn lookup_session_media_engine(handle: i64) -> Option<Arc<SessionMediaEngine>> {
    SESSION_MEDIA_REGISTRY
        .read()
        .unwrap_or_else(|p| p.into_inner())
        .get(&handle)
        .and_then(Weak::upgrade)
}

impl Drop for MobileRemoteSession {
    fn drop(&mut self) {
        self.media_engine.detach_surface();
        self.session_closed_cancel.cancel();
        self.rpc_hub.fail_all("远控会话对象已释放");
        if let Some(cancel) = self
            .mirror
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .pump_cancel
            .take()
        {
            cancel.cancel();
        }
        unregister_session_media_engine(self.handle_id);
    }
}

#[derive(Clone, Debug)]
pub(crate) struct SessionUiMirrorState {
    pub(crate) interaction_mode: MobileInteractionMode,
    pub(crate) quality_preset: MobileQualityPreset,
    pub(crate) adaptive: AdaptiveDisplayState,
    pub(crate) window_fit: MobileWindowFitState,
    pub(crate) mic_passthrough_enabled: bool,
    pub(crate) host_audio_muted: bool,
    pub(crate) privacy_curtain_enabled: bool,
    pub(crate) auto_lock_on_disconnect: bool,
    pub(crate) connect_request: ViewerConnectRequest,
    pub(crate) pump_cancel: Option<CancellationToken>,
    /// 远端主动发送 `SessionClosing { reason }` 或服务接管重连耗尽时保留的真实错误原因。
    pub(crate) remote_failure: Option<String>,
}

pub(crate) enum NonBlockingInputCmd {
    MouseMove {
        display_id: u16,
        x_norm: u16,
        y_norm: u16,
    },
    MouseRelative {
        dx: i16,
        dy: i16,
    },
    Reliable(ReliableInputEvent),
    ForceReleaseModifiers,
}

/// 启动单会话专用的无锁/非阻塞输入消费任务（会话关闭取消令牌触发时立即退出，零协程残留）。
pub(crate) fn spawn_input_pump(
    rt_handle: &tokio::runtime::Handle,
    orchestrator: Arc<ViewerSessionOrchestrator>,
    mut rx: mpsc::UnboundedReceiver<NonBlockingInputCmd>,
    session_closed: CancellationToken,
) {
    rt_handle.spawn(async move {
        loop {
            let cmd = tokio::select! {
                biased;
                _ = session_closed.cancelled() => break,
                maybe = rx.recv() => match maybe {
                    Some(cmd) => cmd,
                    None => break,
                },
            };
            match cmd {
                NonBlockingInputCmd::MouseMove {
                    display_id,
                    x_norm,
                    y_norm,
                } => {
                    let _ = orchestrator
                        .send_mouse_move(display_id, x_norm, y_norm)
                        .await;
                }
                NonBlockingInputCmd::MouseRelative { dx, dy } => {
                    let _ = orchestrator.send_mouse_relative(dx, dy).await;
                }
                NonBlockingInputCmd::Reliable(ev) => {
                    let _ = orchestrator.send_reliable_input(ev).await;
                }
                NonBlockingInputCmd::ForceReleaseModifiers => {
                    let _ = orchestrator.release_all_modifiers().await;
                }
            }
        }
    });
}

impl MobileRemoteSession {
    /// 检查当前是否允许向被控端发送键鼠按下/移动事件（观看模式或非推流阶段严格拦截）。
    pub(crate) fn allows_outgoing_input(&self) -> bool {
        let mode = self
            .mirror
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .interaction_mode;
        if mode == MobileInteractionMode::ViewOnly {
            return false;
        }
        self.allows_input_release()
    }

    /// 检查当前是否允许发送按键/鼠标键抬起释放事件：只要会话处于推流态且服务端已授全控权即放行，
    /// 即使本端刚切入 `ViewOnly` 模式也必须允许补发释放，彻底根除切模式瞬间的远端卡键/卡拖拽。
    pub(crate) fn allows_input_release(&self) -> bool {
        let snap = self.orchestrator.snapshot();
        snap.phase == SessionPhase::Streaming && is_full_control(snap.access_mode)
    }

    /// 检查当前是否允许改变被控端状态（既要求服务端授予完整控制权，也要求本端未处于「观看模式」防误触锁）。
    pub(crate) fn ensure_remote_mutation_permitted(
        &self,
        action_desc: &str,
    ) -> Result<(), MobileError> {
        if !is_full_control(self.orchestrator.snapshot().access_mode) {
            return Err(MobileError::PermissionDenied {
                reason: format!("当前远控会话处于只读观看授权，无法{action_desc}"),
            });
        }
        let mode = self
            .mirror
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .interaction_mode;
        if mode == MobileInteractionMode::ViewOnly {
            return Err(MobileError::PermissionDenied {
                reason: format!("当前处于观看模式，请先解锁操控模式后再{action_desc}"),
            });
        }
        Ok(())
    }

    /// 重连前清空外层光标缓存；新泵会按新代次重新协商，旧形状不得在过渡期继续绘制。
    pub(crate) fn reset_cursor_overlay_for_reconnect(&self) {
        self.listener
            .on_cursor_updated(MobileCursorSnapshot::hidden());
    }

    /// 推送最新会话快照至外层监听器（先在锁外构造快照，严防跨 FFI 重入死锁）。
    pub(crate) fn emit_snapshot_changed(&self) {
        let snap = self.build_snapshot();
        self.listener.on_session_snapshot_changed(snap);
    }

    /// 构造完整的跨语言 `MobileSessionSnapshot`（优先取 `SessionMediaEngine` 已观测到的真实解码尺寸）。
    pub(crate) fn build_snapshot(&self) -> MobileSessionSnapshot {
        let core = self.orchestrator.snapshot();
        let mirror = self
            .mirror
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let closed_by_user = self.closed_by_user.load(Ordering::Acquire);
        let takeover_reconnecting =
            self.service_takeover_reconnecting.load(Ordering::Acquire) && !closed_by_user;
        let network_reconnecting =
            self.network_reconnecting.load(Ordering::Acquire) && !closed_by_user;
        let (phase, reconnect_attempt, last_error) = if takeover_reconnecting {
            (
                MobileSessionPhase::Reconnecting,
                self.service_takeover_attempt.load(Ordering::Acquire).max(1) as i32,
                None,
            )
        } else if network_reconnecting {
            (
                MobileSessionPhase::Reconnecting,
                self.network_reconnect_attempt
                    .load(Ordering::Acquire)
                    .max(1) as i32,
                None,
            )
        } else if !closed_by_user && let Some(remote_err) = mirror.remote_failure.clone() {
            (MobileSessionPhase::Failed, 0, Some(remote_err))
        } else {
            let attempt = match core.phase {
                SessionPhase::Reconnecting { attempt } => attempt as i32,
                _ => 0,
            };
            (
                MobileSessionPhase::from(core.phase),
                attempt,
                core.last_error,
            )
        };
        let (media_w, media_h, media_codec, _) = self.media_engine.video_telemetry_meta();
        let (video_width, video_height, adjustment_reasons) = match &core.negotiated {
            Some(neg) => {
                let w = if media_codec.is_some() && media_w > 0 {
                    media_w
                } else {
                    neg.width
                };
                let h = if media_codec.is_some() && media_h > 0 {
                    media_h
                } else {
                    neg.height
                };
                (w as i32, h as i32, neg.adjustment_reasons.clone())
            }
            None => (media_w as i32, media_h as i32, Vec::new()),
        };
        let host_label = core
            .remote_host_name
            .unwrap_or_else(|| core.target_endpoint.short_label());
        let mut capabilities = core
            .remote_capabilities
            .as_ref()
            .map(MobileHostCapabilities::from)
            .unwrap_or_default();
        capabilities.supports_mobile_viewport_fit = self.peer_supports_mobile_viewport_fit();
        let frame_delay = core.telemetry.frame_delay_ms();
        let telemetry = MobileTelemetry {
            path_kind: MobileTransportPath::from(core.telemetry.path_kind),
            rtt_ms: core.telemetry.rtt_ms as i32,
            fps: core.telemetry.fps,
            bitrate_kbps: core.telemetry.bitrate_kbps as i32,
            encode_ms: core.telemetry.encode_ms,
            decode_ms: core.telemetry.decode_ms,
            frame_delay_ms: frame_delay,
            packet_loss_pct: core.telemetry.packet_loss_pct,
            codec_name: format_codec_label(
                core.telemetry
                    .codec
                    .or(media_codec)
                    .or_else(|| core.negotiated.as_ref().map(|n| n.selected_codec)),
            ),
            hw_accelerated: core.telemetry.hw_accelerated,
            remote_addr: core.telemetry.remote_addr,
            local_addr: core.telemetry.local_addr,
            jitter_ms: core.telemetry.jitter_ms as i32,
            tx_bitrate_kbps: core.telemetry.tx_bitrate_kbps as i32,
            host_hw_encode: core.telemetry.host_hw_encode,
            capture_backend: core.telemetry.capture_backend,
        };

        MobileSessionSnapshot {
            session_id: core.session_id.to_string(),
            phase,
            reconnect_attempt,
            target_endpoint: core.target_endpoint.as_str().to_owned(),
            remote_host_name: host_label,
            remote_os: core
                .remote_os
                .map(MobileDeviceOs::from)
                .unwrap_or(MobileDeviceOs::Unknown),
            granted_full_control: is_full_control(core.access_mode),
            interaction_mode: if is_full_control(core.access_mode) {
                mirror.interaction_mode
            } else {
                MobileInteractionMode::ViewOnly
            },
            quality_preset: mirror.quality_preset,
            target_fps: i32::from(core.profile.target_fps),
            video_width,
            video_height,
            active_display_id: core.active_display_id.map(i32::from).unwrap_or(0),
            displays: core.displays.iter().map(MobileDisplayItem::from).collect(),
            adaptive_display_enabled: mirror.adaptive.enabled,
            adaptive_virtual_display_id: mirror.adaptive.virtual_display_id.map(i32::from),
            adaptive_display_exclusive: mirror.adaptive.exclusive,
            adaptive_display_pending: mirror.adaptive.is_pending(),
            force_relay: core.force_relay,
            local_audio_muted: self.media_engine.audio().is_local_muted(),
            mic_passthrough_enabled: mirror.mic_passthrough_enabled,
            host_audio_muted: mirror.host_audio_muted,
            privacy_curtain_enabled: mirror.privacy_curtain_enabled,
            auto_lock_on_disconnect: mirror.auto_lock_on_disconnect,
            capabilities,
            telemetry,
            adjustment_reasons,
            last_error,
            mobile_window_fit_enabled: mirror.window_fit.enabled,
            mobile_window_fit_active: mirror.window_fit.active,
            mobile_window_fit_user_overridden: mirror.window_fit.user_overridden,
            mobile_window_fit_detail: mirror.window_fit.detail,
            remote_font_zoom_steps: mirror.window_fit.font_zoom_steps,
        }
    }

    /// 发送任意 Plane 0 控制消息。
    pub(crate) async fn send_raw_control(&self, msg: ControlMessage) -> Result<(), MobileError> {
        let transport = self
            .orchestrator
            .active_transport()
            .ok_or_else(|| MobileError::network("会话传输连接尚未就绪或已断开"))?;
        Ok(transport.send_control(&msg).await?)
    }

    /// 返回当前会话三平面数据泵绑定的取消令牌克隆（供生命周期诊断与外置回归测试观测，不导出至 UniFFI）。
    pub fn active_pump_cancel_token(&self) -> Option<CancellationToken> {
        self.mirror
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .pump_cancel
            .clone()
    }

    /// 执行有界优雅断开全套清理：停硬解 -> 停输入泵与应答等待 -> 释放修饰键 -> 分离自适应虚拟屏 -> 可选自动锁屏 -> 关闭传输。
    pub(crate) async fn disconnect_inner(
        self: &Arc<Self>,
        reason: &str,
    ) -> Result<(), MobileError> {
        self.closed_by_user.store(true, Ordering::Release);
        self.clear_service_takeover_deadline();
        self.service_takeover_reconnecting
            .store(false, Ordering::Release);
        self.service_takeover_attempt.store(0, Ordering::Release);
        self.network_reconnecting.store(false, Ordering::Release);
        self.network_reconnect_attempt.store(0, Ordering::Release);
        self.media_engine.detach_surface();
        self.session_closed_cancel.cancel();
        self.rpc_hub.fail_all(reason);
        let (maybe_cancel, maybe_vid, maybe_fit_restore, auto_lock) = {
            let mut guard = self.mirror.lock().unwrap_or_else(|p| p.into_inner());
            let (vid, _) = guard.adaptive.disable();
            let fit_restore = guard.window_fit.take_teardown_restore_params();
            guard.remote_failure = None;
            (
                guard.pump_cancel.take(),
                vid,
                fit_restore,
                guard.auto_lock_on_disconnect,
            )
        };
        if let Some(cancel) = maybe_cancel {
            cancel.cancel();
        }

        if let Some(transport) = self.orchestrator.active_transport() {
            let step_budget = Duration::from_millis(600);
            let _ = tokio::time::timeout(
                step_budget,
                transport.send_control(&ControlMessage::InputReliable(
                    ReliableInputEvent::ReleaseAllModifiers,
                )),
            )
            .await;
            if self.peer_supports_mobile_viewport_fit()
                && let Some(fit_params) = maybe_fit_restore
                && is_full_control(self.orchestrator.snapshot().access_mode)
            {
                let _ = tokio::time::timeout(
                    step_budget,
                    transport.send_control(&fit_params.to_message()),
                )
                .await;
            }
            if let Some(vid) = maybe_vid {
                let _ = tokio::time::timeout(
                    step_budget,
                    transport
                        .send_control(&ControlMessage::DetachVirtualDisplay { display_id: vid }),
                )
                .await;
            }
            if auto_lock && is_full_control(self.orchestrator.snapshot().access_mode) {
                let _ = tokio::time::timeout(
                    step_budget,
                    transport
                        .send_control(&ControlMessage::PowerAction(RemotePowerAction::LockScreen)),
                )
                .await;
            }
        }

        let target_ep = self.target_endpoint();
        self.runtime
            .transport_hub
            .current_transport()
            .set_force_relay(false);
        let deadline = ShutdownDeadline::from_timeout(Duration::from_secs(2));
        let _ = self.orchestrator.disconnect(reason, deadline).await;
        // 视频会话关闭会扰动底层 Magicsock 对同一节点的路径表，必须同步驱逐轻量池缓存迫使下次工具连接全新握手
        self.runtime.lightweight_pool.evict(&target_ep).await;
        self.runtime.unregister_live_session(self.handle_id);
        unregister_session_media_engine(self.handle_id);
        self.emit_snapshot_changed();
        Ok(())
    }

    /// 返回当前会话已激活的底层 QUIC 传输连接（供文件传输多路复用）。
    pub(crate) fn active_transport(&self) -> Option<Arc<dyn PeerTransport>> {
        self.orchestrator.active_transport()
    }

    /// 返回当前会话的目标节点公钥标识。
    pub(crate) fn target_endpoint(&self) -> EndpointIdentity {
        self.orchestrator.snapshot().target_endpoint
    }
}
