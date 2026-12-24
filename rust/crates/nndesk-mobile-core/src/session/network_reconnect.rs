//! 移动端切网或意外断流时的单飞有界自动平滑重连状态机。
//! 从 `session/reconnect.rs` 拆出以保持单文件 <= 500 行，并集中维护 Dekker `SeqCst` 防丢唤醒、
//! 手动重连协同以及 `HostServiceTakeover` 抢占时的状态清理。
//!
//! @author kongweiguang

use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use nndesk_domain::{SessionGeneration, SessionPhase};

use crate::{error::MobileError, session::MobileRemoteSession};

/// 网络切换/断流自动重连单飞 RAII 守卫：
/// 确保后台重试协程无论正常返回、取消、被服务接管抢占还是 panic 退出，
/// 均原子归零 `network_reconnecting`、`network_reconnect_attempt` 与单飞标志。
struct NetworkAutoReconnectGuard {
    session: Arc<MobileRemoteSession>,
    armed: bool,
}

impl Drop for NetworkAutoReconnectGuard {
    fn drop(&mut self) {
        if self.armed {
            self.session
                .network_reconnecting
                .store(false, Ordering::Release);
            self.session
                .network_reconnect_attempt
                .store(0, Ordering::Release);
            self.session
                .network_reconnect_in_flight
                .store(false, Ordering::SeqCst);
        }
    }
}

/// 移动端切网或意外断流时的单飞有界自动平滑重连：
/// - 立即将对外快照切入非阻断 `MobileSessionPhase::Reconnecting`，避免 Wi-Fi ↔ 5G 切换间隙直接弹「连接未能建立」；
/// - 采用递增退避重试 6 轮，并在每次退避等待中监听 `runtime.network_ready_notify`，
///   一旦新网络完成 `force_rebind` 即 0ms 提前唤醒重连；
/// - 通过 `network_reconnect_epoch` + `SeqCst` 双重校验，防止在 `finish_reconnected_session` 期间
///   到达的二次断流或新切网事件丢失；
/// - 遭遇鉴权拒绝立即终止并上报，全部重试耗尽后再收敛至 `Failed` 终态。
pub(crate) fn spawn_network_auto_reconnect(
    session: Arc<MobileRemoteSession>,
    initial_expected_gen: Option<SessionGeneration>,
) {
    if session.closed_by_user.load(Ordering::Acquire)
        || session.session_closed_cancel.is_cancelled()
        || session
            .service_takeover_reconnecting
            .load(Ordering::Acquire)
    {
        return;
    }
    if let Some(expected) = initial_expected_gen {
        let snap = session.orchestrator.snapshot();
        // 若在重绑期间已由断流回调完成换代并恢复推流，则不再二次切入 Reconnecting 闪屏。
        if snap.generation != expected && snap.phase == SessionPhase::Streaming {
            return;
        }
    }

    // Dekker 协议双向均使用 SeqCst，避免 ARM64 StoreLoad 重排导致重连收尾期二次断流被吞。
    session
        .network_reconnect_epoch
        .fetch_add(1, Ordering::SeqCst);
    if session
        .network_reconnect_in_flight
        .swap(true, Ordering::SeqCst)
    {
        // 已有自动重连循环在途：直接唤醒正在退避睡眠中的循环立即重试。
        session.runtime.network_ready_notify.notify_waiters();
        return;
    }

    let handle = session.runtime.tokio_rt.handle().clone();
    handle.spawn(async move {
        let mut guard = NetworkAutoReconnectGuard {
            session: Arc::clone(&session),
            armed: true,
        };
        const RETRY_DELAYS_MS: [u64; 6] = [0, 600, 1200, 2000, 3000, 4000];
        let mut cycle_expected_gen = initial_expected_gen;

        loop {
            let observed_epoch = session.network_reconnect_epoch.load(Ordering::SeqCst);
            if session.closed_by_user.load(Ordering::Acquire)
                || session.session_closed_cancel.is_cancelled()
                || session
                    .service_takeover_reconnecting
                    .load(Ordering::Acquire)
            {
                return;
            }
            session.network_reconnecting.store(true, Ordering::Release);
            session
                .network_reconnect_attempt
                .store(1, Ordering::Release);
            session.emit_snapshot_changed();

            let mut last_err: Option<String> = None;
            let mut last_rebound_epoch =
                session.runtime.network_rebound_epoch.load(Ordering::SeqCst);
            let mut recovered = false;

            for (idx, delay_ms) in RETRY_DELAYS_MS.into_iter().enumerate() {
                if delay_ms > 0 {
                    let notified = session.runtime.network_ready_notify.notified();
                    tokio::pin!(notified);
                    notified.as_mut().enable();
                    if session.runtime.network_rebound_epoch.load(Ordering::SeqCst)
                        == last_rebound_epoch
                        && session.network_reconnect_epoch.load(Ordering::SeqCst) == observed_epoch
                    {
                        tokio::select! {
                            biased;
                            _ = session.session_closed_cancel.cancelled() => return,
                            _ = notified => {}
                            _ = tokio::time::sleep(Duration::from_millis(delay_ms)) => {}
                        }
                    }
                }
                last_rebound_epoch = session.runtime.network_rebound_epoch.load(Ordering::SeqCst);
                if session.closed_by_user.load(Ordering::Acquire)
                    || session.session_closed_cancel.is_cancelled()
                    || session
                        .service_takeover_reconnecting
                        .load(Ordering::Acquire)
                {
                    return;
                }
                // 若在退避期间用户手动点击「立即重试」并已成功恢复（清空了 network_reconnecting），
                // 且没有新的切网/断流代次到来，则直接结束后台循环，不破坏刚建好的连接。
                if idx > 0
                    && !session.network_reconnecting.load(Ordering::Acquire)
                    && session.network_reconnect_epoch.load(Ordering::SeqCst) == observed_epoch
                {
                    recovered = true;
                    break;
                }
                session
                    .network_reconnect_attempt
                    .store((idx + 1) as u32, Ordering::Release);
                session.emit_snapshot_changed();

                let expected = if idx == 0 { cycle_expected_gen } else { None };
                match session.trigger_network_reconnect_inner(expected).await {
                    Ok(()) => {
                        recovered = true;
                        break;
                    }
                    Err(MobileError::AuthFailed { reason }) => {
                        last_err = Some(reason);
                        break;
                    }
                    Err(err) => {
                        if session.closed_by_user.load(Ordering::Acquire)
                            || session.session_closed_cancel.is_cancelled()
                            || session
                                .service_takeover_reconnecting
                                .load(Ordering::Acquire)
                        {
                            return;
                        }
                        last_err = Some(err.to_string());
                    }
                }
            }

            session.network_reconnecting.store(false, Ordering::Release);
            session
                .network_reconnect_attempt
                .store(0, Ordering::Release);

            if recovered {
                session.emit_snapshot_changed();
                if session.network_reconnect_epoch.load(Ordering::SeqCst) == observed_epoch {
                    guard.armed = false;
                    session
                        .network_reconnect_in_flight
                        .store(false, Ordering::SeqCst);
                    if session.network_reconnect_epoch.load(Ordering::SeqCst) == observed_epoch {
                        return;
                    }
                    // 释放单飞标志窗口内又有新断流/切网到来：尝试重新接管，避免尾部事件丢失。
                    if session
                        .network_reconnect_in_flight
                        .swap(true, Ordering::SeqCst)
                    {
                        return;
                    }
                    guard.armed = true;
                }
                cycle_expected_gen = None;
                continue;
            }

            if !session.closed_by_user.load(Ordering::Acquire)
                && !session.session_closed_cancel.is_cancelled()
                && !session
                    .service_takeover_reconnecting
                    .load(Ordering::Acquire)
            {
                let final_reason =
                    last_err.unwrap_or_else(|| "网络切换后自动重连超时，请点击重新连接".to_owned());
                session.fail_session_from_remote(final_reason).await;
            }
            return;
        }
    });
}
