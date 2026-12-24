//! 远控会话断线自动重连、高权限服务接管（`HostServiceTakeover`）有界无损移交与终态故障收敛。
//! 从 `session/lifecycle.rs` 拆出以保持单文件 <= 500 行，并在重连/接管恢复后自动同步或重挂自适应虚拟屏。
//!
//! @author kongweiguang

use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

use nndesk_application::{AppError, ShutdownDeadline};
use nndesk_domain::{SessionGeneration, SessionPhase};
use tokio_util::sync::CancellationToken;

use crate::{
    error::MobileError,
    session::{
        MobileRemoteSession,
        adaptive::AdaptiveDisplayState,
        lifecycle::unregister_session_media_engine,
        pumps::{MobileCursorPumpState, spawn_session_pumps_with_cursor_state},
    },
};

/// 被控端宣告 `HostServiceTakeover` 后允许静默转入服务接管重连的最大等待窗口（15 秒）。
///
/// 设计原因与约束：有界 TTL 确保偶发未兑现的移交通知自动过期，绝不会在数分钟后劫持无关的 `SessionClosing` 或断流错误。
pub const SERVICE_TAKEOVER_PENDING_TTL: Duration = Duration::from_secs(15);

/// 判断服务接管待命截止时刻在给定 `now` 是否仍处于有效窗口内（纯函数供确定性边界单测复用）。
pub fn is_service_takeover_deadline_active(deadline: Option<Instant>, now: Instant) -> bool {
    deadline.is_some_and(|until| now <= until)
}

impl MobileRemoteSession {
    /// 记录被控端 `HostServiceTakeover` 移交通知的 15 秒有界截止时刻。
    ///
    /// 设计原因与约束：用 `Instant + SERVICE_TAKEOVER_PENDING_TTL` 替代无界布尔标志，
    /// 避免未兑现的服务切换预告长期滞留并在后续劫持无关的远端关闭原因。
    pub(crate) fn arm_service_takeover_deadline(&self) {
        let mut guard = self
            .service_takeover_deadline
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        *guard = Some(Instant::now() + SERVICE_TAKEOVER_PENDING_TTL);
    }

    /// 原子消费服务接管待命截止时刻，仅在未超过 15 秒 TTL 时返回 `true`。
    pub(crate) fn take_valid_service_takeover_deadline(&self) -> bool {
        let deadline = self
            .service_takeover_deadline
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        is_service_takeover_deadline_active(deadline, Instant::now())
    }

    /// 显式清空服务接管待命截止时刻（在断流重连、远端终态失败与主动断开时调用，阻断跨代次残留）。
    pub(crate) fn clear_service_takeover_deadline(&self) {
        *self
            .service_takeover_deadline
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
    }

    /// 处理远端主动下发的 `ControlMessage::SessionClosing { reason }`：
    /// - 本地主动退出期间直接忽略；
    /// - 若此前已收到 `HostServiceTakeover` 移交通知且尚未超过 15 秒 TTL，则转入非破坏服务接管自动重连而不报红框；
    /// - 否则保留 `remote_failure = Some(reason)`、切为 `MobileSessionPhase::Failed` 并回调 `on_session_error`。
    pub(crate) async fn on_remote_session_closing(
        self: &Arc<Self>,
        closing_gen: SessionGeneration,
        reason: String,
    ) {
        if self.closed_by_user.load(Ordering::Acquire) || self.session_closed_cancel.is_cancelled()
        {
            return;
        }
        let snap = self.orchestrator.snapshot();
        if snap.generation != closing_gen || snap.phase.is_terminal() {
            return;
        }
        if self.take_valid_service_takeover_deadline() {
            self.begin_service_takeover_reconnect().await;
            return;
        }
        let normalized = normalize_remote_close_reason(&reason);
        self.fail_session_from_remote(normalized).await;
    }

    /// 将远端主动关闭或服务接管自动重连耗尽收敛为可诊断的 `Failed` 终态，保留错误文案并回收媒体与传输句柄。
    ///
    /// 设计原因与约束：先完成底层传输与连接池回收，再原子发布 `remote_failure`、回调 `on_session_error`
    /// 并推送 `Failed` 快照，确保观测到终态 `Failed` 时错误通知已送达且旧连接已释放。
    pub(crate) async fn fail_session_from_remote(self: &Arc<Self>, reason: String) {
        if self.closed_by_user.load(Ordering::Acquire) {
            return;
        }
        self.clear_service_takeover_deadline();
        self.service_takeover_reconnecting
            .store(false, Ordering::Release);
        self.service_takeover_attempt.store(0, Ordering::Release);
        self.network_reconnecting.store(false, Ordering::Release);
        self.network_reconnect_attempt.store(0, Ordering::Release);
        self.media_engine.detach_surface();
        self.session_closed_cancel.cancel();
        self.rpc_hub.fail_all(&reason);
        let maybe_cancel = {
            let mut guard = self.mirror.lock().unwrap_or_else(|p| p.into_inner());
            guard.adaptive.disable();
            guard.pump_cancel.take()
        };
        if let Some(cancel) = maybe_cancel {
            cancel.cancel();
        }

        let target_ep = self.target_endpoint();
        let deadline = ShutdownDeadline::from_timeout(Duration::from_secs(2));
        let _ = self.orchestrator.disconnect(&reason, deadline).await;
        self.runtime.lightweight_pool.evict(&target_ep).await;
        self.runtime.unregister_live_session(self.handle_id);
        unregister_session_media_engine(self.handle_id);
        {
            let mut guard = self.mirror.lock().unwrap_or_else(|p| p.into_inner());
            guard.remote_failure = Some(reason.clone());
        }
        self.listener.on_session_error(reason);
        self.emit_snapshot_changed();
    }

    /// 收到 `HostServiceTakeover` 后断开旧桌面宿主连接并启动后台有界退避自动重连，期间对外呈现 `Reconnecting`。
    async fn begin_service_takeover_reconnect(self: &Arc<Self>) {
        self.rpc_hub.fail_all("被控端正在切换至高权限系统服务");
        self.network_reconnecting.store(false, Ordering::Release);
        self.network_reconnect_attempt.store(0, Ordering::Release);
        self.service_takeover_reconnecting
            .store(true, Ordering::Release);
        self.service_takeover_attempt.store(1, Ordering::Release);
        let maybe_cancel = {
            let mut guard = self.mirror.lock().unwrap_or_else(|p| p.into_inner());
            guard.remote_failure = None;
            guard.pump_cancel.take()
        };
        if let Some(cancel) = maybe_cancel {
            cancel.cancel();
        }
        self.reset_cursor_overlay_for_reconnect();
        let target_ep = self.target_endpoint();
        let deadline = ShutdownDeadline::from_timeout(Duration::from_secs(1));
        let _ = self
            .orchestrator
            .disconnect("host service takeover", deadline)
            .await;
        self.runtime.lightweight_pool.evict(&target_ep).await;
        self.emit_snapshot_changed();
        spawn_service_takeover_auto_reconnect(Arc::clone(self));
    }

    /// 单轮执行被控端服务接管自动重连；返回 `Ok(true)` 表示已恢复推流，`Ok(false)` 表示应退出重试循环。
    pub(crate) async fn attempt_service_takeover_reconnect(
        self: &Arc<Self>,
        deadline: ShutdownDeadline,
    ) -> Result<bool, AppError> {
        let _reconnect_guard = self.reconnect_mutex.lock().await;
        if self.closed_by_user.load(Ordering::Acquire) || self.session_closed_cancel.is_cancelled()
        {
            return Ok(false);
        }
        let current = self.orchestrator.snapshot();
        if current.phase == SessionPhase::Streaming {
            self.service_takeover_reconnecting
                .store(false, Ordering::Release);
            self.service_takeover_attempt.store(0, Ordering::Release);
            self.emit_snapshot_changed();
            return Ok(true);
        }
        self.runtime
            .lightweight_pool
            .evict(&self.target_endpoint())
            .await;
        self.rpc_hub.fail_all("网络切换重连中，控制通道已重置");
        let mut req = {
            let mut guard = self.mirror.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(old_cancel) = guard.pump_cancel.take() {
                old_cancel.cancel();
            }
            guard.connect_request.clone()
        };
        if let Ok(refreshed_addr) = self
            .runtime
            .resolve_peer_address(
                req.target.endpoint_id.as_str(),
                &req.target.direct_addrs,
                req.target.relay_url.as_deref(),
            )
            .await
        {
            req.target = refreshed_addr;
        }
        let reconnected = if current.phase.is_terminal() {
            self.orchestrator.connect(req, deadline).await?
        } else {
            self.orchestrator
                .reconnect("host service takeover", req, deadline)
                .await?
        };
        if self.closed_by_user.load(Ordering::Acquire)
            || self.session_closed_cancel.is_cancelled()
            || reconnected.phase.is_terminal()
        {
            return Ok(false);
        }
        self.finish_reconnected_session(&reconnected).await;
        Ok(true)
    }

    /// 底层控制流意外中断时按代次启动有界自动平滑重连（期间保持 `Reconnecting` 而不立刻弹出失败阻断窗）；
    /// 仅当全部重试耗尽或遭遇鉴权拒绝时才收敛为 `Failed` 终态。
    pub(crate) async fn on_transport_dropped(
        self: &Arc<Self>,
        dropped_gen: SessionGeneration,
        reason: &str,
    ) {
        if self.closed_by_user.load(Ordering::Acquire) || self.session_closed_cancel.is_cancelled()
        {
            return;
        }
        let snap = self.orchestrator.snapshot();
        if snap.generation != dropped_gen || snap.phase.is_terminal() {
            return;
        }
        if self.take_valid_service_takeover_deadline() {
            self.begin_service_takeover_reconnect().await;
            return;
        }
        self.rpc_hub.fail_all(reason);
        crate::session::network_reconnect::spawn_network_auto_reconnect(
            Arc::clone(self),
            Some(dropped_gen),
        );
    }

    /// 执行 Wi-Fi ↔ 5G 切网或手动触发的单飞代次平滑重连，并重新拉起三平面数据泵。
    pub(crate) async fn trigger_network_reconnect(self: &Arc<Self>) -> Result<(), MobileError> {
        self.trigger_network_reconnect_inner(None).await
    }

    /// 单飞串行化切网、断流与手动重连：持有 `reconnect_mutex` 防止并发重入泄漏旧后台泵。
    pub(crate) async fn trigger_network_reconnect_inner(
        self: &Arc<Self>,
        expected_gen: Option<SessionGeneration>,
    ) -> Result<(), MobileError> {
        let _reconnect_guard = self.reconnect_mutex.lock().await;
        let current = self.orchestrator.snapshot();
        let in_service_takeover = self.service_takeover_reconnecting.load(Ordering::Acquire);
        let in_network_reconnect = self.network_reconnecting.load(Ordering::Acquire);
        if self.closed_by_user.load(Ordering::Acquire)
            || self.session_closed_cancel.is_cancelled()
            || (current.phase.is_terminal() && !in_service_takeover && !in_network_reconnect)
        {
            return Ok(());
        }
        // 仅当新代次已处于正常推流态时才视为已恢复跳过；若已换代但仍非推流态，必须继续执行重连。
        if let Some(expected) = expected_gen
            && current.generation != expected
            && current.phase == SessionPhase::Streaming
        {
            return Ok(());
        }
        self.clear_service_takeover_deadline();
        self.runtime
            .lightweight_pool
            .evict(&self.target_endpoint())
            .await;
        self.rpc_hub.fail_all("网络切换重连中，控制通道已重置");
        let mut req = {
            let mut guard = self.mirror.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(old_cancel) = guard.pump_cancel.take() {
                old_cancel.cancel();
            }
            guard.connect_request.clone()
        };
        self.reset_cursor_overlay_for_reconnect();
        if let Ok(refreshed_addr) = self
            .runtime
            .resolve_peer_address(
                req.target.endpoint_id.as_str(),
                &req.target.direct_addrs,
                req.target.relay_url.as_deref(),
            )
            .await
        {
            req.target = refreshed_addr;
        }
        self.emit_snapshot_changed();

        let deadline = ShutdownDeadline::from_timeout(Duration::from_secs(12));
        let reconnected = if current.phase.is_terminal() {
            self.orchestrator.connect(req, deadline).await?
        } else {
            self.orchestrator
                .reconnect("mobile network switch", req, deadline)
                .await?
        };

        if self.closed_by_user.load(Ordering::Acquire) || self.session_closed_cancel.is_cancelled()
        {
            if let Some(old_cancel) = self
                .mirror
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .pump_cancel
                .take()
            {
                old_cancel.cancel();
            }
            return Ok(());
        }
        if reconnected.phase.is_terminal() {
            if let Some(old_cancel) = self
                .mirror
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .pump_cancel
                .take()
            {
                old_cancel.cancel();
            }
            return Err(MobileError::network("重连后会话进入终态"));
        }

        self.finish_reconnected_session(&reconnected).await;
        Ok(())
    }

    /// 统一收敛重连/服务接管成功后的收尾动作：更新流参数、重启三平面泵、同步或重挂自适应虚拟屏并推送快照。
    async fn finish_reconnected_session(
        self: &Arc<Self>,
        reconnected: &nndesk_application::ViewerSessionSnapshot,
    ) {
        self.service_takeover_reconnecting
            .store(false, Ordering::Release);
        self.service_takeover_attempt.store(0, Ordering::Release);
        // 新代次被控端音频序号从 0 重启，旧抖动缓冲会把新流判迟到永久丢弃，必须重置。
        self.media_engine.audio().reset_playback();
        self.network_reconnecting.store(false, Ordering::Release);
        self.network_reconnect_attempt.store(0, Ordering::Release);
        if let Some(neg) = &reconnected.negotiated {
            self.media_engine
                .update_stream_params(neg.selected_codec, neg.width, neg.height);
        }
        let next_cancel = CancellationToken::new();
        {
            let mut guard = self.mirror.lock().unwrap_or_else(|p| p.into_inner());
            guard.remote_failure = None;
            if let Some(old_cancel) = guard.pump_cancel.replace(next_cancel.clone()) {
                old_cancel.cancel();
            }
        }
        let _ = AdaptiveDisplayState::default;
        self.rpc_hub.reset_for_reconnect();
        if let Some(ext) = self.orchestrator.remote_capabilities_ext() {
            self.runtime.lightweight_pool.record_peer_tier(
                &self.target_endpoint(),
                crate::runtime::control_rpc::PeerProtocolTier::ConfirmedV3(ext.clone()),
            );
            self.rpc_hub.on_peer_capabilities_ext(ext);
            let _ = self
                .orchestrator
                .send_peer_capabilities_ext(
                    crate::runtime::control_rpc::mobile_viewer_capabilities_ext(),
                )
                .await;
        }
        self.reset_cursor_overlay_for_reconnect();
        let peer_capabilities = self
            .orchestrator
            .remote_capabilities_ext()
            .or_else(|| self.rpc_hub.remote_capabilities_ext());
        // 新泵只以 confirmed_presentation_epoch 或 legacy 证据释放 hold，帧先到不会触发语义误判。
        spawn_session_pumps_with_cursor_state(
            self,
            reconnected.generation,
            next_cancel,
            MobileCursorPumpState::new_for_reconnect(reconnected.generation, peer_capabilities),
        );
        self.resync_adaptive_after_reconnect(&reconnected.displays)
            .await;
        self.resync_window_fit_after_reconnect().await;
        self.emit_snapshot_changed();
    }
}

/// 服务托管自动重连单飞 RAII 守卫：确保后台重试协程无论正常返回、取消或错误退出均归零单飞标志。
struct ServiceTakeoverReconnectGuard(Arc<MobileRemoteSession>);

impl Drop for ServiceTakeoverReconnectGuard {
    fn drop(&mut self) {
        self.0
            .service_takeover_in_flight
            .store(false, Ordering::Release);
    }
}

/// 在被控端发出 `HostServiceTakeover` 移交服务托管后，以单飞有界递增退避自动重连至新托管端点。
pub(crate) fn spawn_service_takeover_auto_reconnect(session: Arc<MobileRemoteSession>) {
    if session
        .service_takeover_in_flight
        .swap(true, Ordering::AcqRel)
    {
        return;
    }
    let handle = session.runtime.tokio_rt.handle().clone();
    handle.spawn(async move {
        let _guard = ServiceTakeoverReconnectGuard(Arc::clone(&session));
        const RETRY_DELAYS_MS: [u64; 6] = [400, 1000, 1500, 2000, 2500, 3000];
        let mut last_err: Option<String> = None;

        for (idx, delay_ms) in RETRY_DELAYS_MS.into_iter().enumerate() {
            tokio::select! {
                biased;
                _ = session.session_closed_cancel.cancelled() => return,
                _ = tokio::time::sleep(Duration::from_millis(delay_ms)) => {}
            }
            if session.closed_by_user.load(Ordering::Acquire) {
                return;
            }
            session
                .service_takeover_attempt
                .store((idx + 1) as u32, Ordering::Release);
            session.emit_snapshot_changed();

            let deadline = ShutdownDeadline::from_timeout(Duration::from_secs(6));
            match session.attempt_service_takeover_reconnect(deadline).await {
                Ok(true) => return,
                Ok(false) => return,
                Err(AppError::AuthFailed(err)) => {
                    last_err = Some(format!(
                        "被控端已切入高权限系统服务，请重新验证后重连：{err}"
                    ));
                    break;
                }
                Err(err) => {
                    if session.closed_by_user.load(Ordering::Acquire) {
                        return;
                    }
                    last_err = Some(err.to_string());
                }
            }
        }

        if !session.closed_by_user.load(Ordering::Acquire)
            && !session.session_closed_cancel.is_cancelled()
        {
            let final_reason = last_err.unwrap_or_else(|| {
                "被控端切换高权限系统服务后自动重连超时，请点击重新连接".to_owned()
            });
            session.fail_session_from_remote(final_reason).await;
        }
    });
}

/// 规范化远端 `SessionClosing { reason }` 文案，避免空白字符串导致界面缺少失败说明。
fn normalize_remote_close_reason(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "远端主机已主动关闭远程会话".to_owned()
    } else {
        trimmed.to_owned()
    }
}
