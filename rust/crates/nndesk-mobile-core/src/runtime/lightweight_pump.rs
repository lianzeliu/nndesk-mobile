//! 免视频流 Plane 0 轻量连接控制面保活与消息接收泵（从 `lightweight_pool.rs` 拆出以保持单文件 <= 500 行）：
//! - 独立发送 `Ping` 与接收 `ControlMessage` 任务，避免与非 cancel-safe 的 `recv_control` 在同一 `select!` 中竞争；
//! - 对高版本被控端发来的未知 `ControlMessage` 安全跳过不断连；
//! - 在收到对端 `PeerCapabilitiesExt` 时自动写入全局协议层级缓存 `ConfirmedV3`。
//!
//! @author kongweiguang

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use nndesk_application::{AppError, ports::transport::PeerTransport};
use nndesk_domain::EndpointIdentity;
use nndesk_protocol::{ControlMessage, PeerCapabilitiesExtInfo, ProtocolError};
use tokio_util::sync::CancellationToken;
use tracing::warn;

use crate::runtime::{
    control_rpc::{ControlRpcHub, PeerProtocolTier},
    lightweight_pool::CachedLightweightConn,
};

/// 判定 `recv_control` 返回的错误是否属于「完整帧已从流中读出、仅因高版本扩展枚举变体而反序列化失败」的可安全跳过错误。
///
/// 设计原因与约束：
/// - 仅放行 `ProtocolError::InvalidTag` 与 `ProtocolError::Codec` 中由 `postcard` 枚举变体不识别（`enum`/`variant`）触发的单帧错误；
/// - 绝不放行 `PayloadTooLarge`、`BufferTooShort` 或 `AppError::Transport`（流 EOF / QUIC 断流），确保帧失步或断网仍立即回收重连。
pub fn is_skippable_unknown_control_error(err: &AppError) -> bool {
    match err {
        AppError::Protocol(ProtocolError::InvalidTag { .. }) => true,
        AppError::Protocol(ProtocolError::Codec(detail)) => {
            let lower = detail.to_ascii_lowercase();
            lower.contains("enum")
                || lower.contains("variant")
                || lower.contains("serde deserialization")
        }
        _ => false,
    }
}

/// 启动单条免视频轻量连接后台保活与接收泵所需的上下文（收敛入参个数，零 `#[allow]`）。
pub(crate) struct LightweightPumpContext {
    pub(crate) entries: Arc<Mutex<HashMap<EndpointIdentity, CachedLightweightConn>>>,
    pub(crate) peer_tiers: Arc<Mutex<HashMap<EndpointIdentity, PeerProtocolTier>>>,
    pub(crate) endpoint_id: EndpointIdentity,
    pub(crate) generation: u64,
    pub(crate) transport: Arc<dyn PeerTransport>,
    pub(crate) rpc_hub: Arc<ControlRpcHub>,
    pub(crate) cancel: CancellationToken,
}

/// 启动免视频轻量连接的后台保活 Ping 任务与 Plane 0 控制消息接收分发泵。
/// 轻量连接也通过同一控制流协商直连，因此升级信令必须回到该连接。
pub(crate) fn spawn_lightweight_control_pump(
    runtime_handle: &tokio::runtime::Handle,
    ctx: LightweightPumpContext,
) {
    let LightweightPumpContext {
        entries,
        peer_tiers,
        endpoint_id,
        generation,
        transport,
        rpc_hub,
        cancel,
    } = ctx;
    // 独立发送任务：避免与非 cancel-safe 的 `recv_control` (`read_exact`) 在同一 `select!` 中竞争造成半包丢字节
    let ping_transport = Arc::clone(&transport);
    let ping_cancel = cancel.clone();
    runtime_handle.spawn(async move {
        let period = Duration::from_secs(6);
        let mut ping_ticker =
            tokio::time::interval_at(tokio::time::Instant::now() + period, period);
        ping_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut ping_seq = 1u64;
        loop {
            tokio::select! {
                biased;
                _ = ping_cancel.cancelled() => break,
                _ = ping_ticker.tick() => {
                    if ping_transport
                        .send_control(&ControlMessage::Ping {
                            seq: ping_seq,
                            client_ts_us: now_unix_micros(),
                        })
                        .await
                        .is_err()
                    {
                        ping_cancel.cancel();
                        break;
                    }
                    ping_seq = ping_seq.wrapping_add(1);
                }
            }
        }
    });

    runtime_handle.spawn(async move {
        loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => break,
                inbound = transport.recv_control() => {
                    match inbound {
                        Ok(Some(ControlMessage::P2pUpgradeSignal(msg))) => {
                            transport.handle_p2p_upgrade_signal(msg);
                        }
                        Ok(Some(ControlMessage::PeerCapabilitiesExt {
                            feature_bits,
                            hw_encode,
                            capture_backend,
                        })) => {
                            transport.configure_p2p_upgrade(feature_bits);
                            let ext = PeerCapabilitiesExtInfo {
                                feature_bits,
                                hw_encode,
                                capture_backend,
                            };
                            peer_tiers
                                .lock()
                                .unwrap_or_else(|p| p.into_inner())
                                .insert(endpoint_id.clone(), PeerProtocolTier::ConfirmedV3(ext.clone()));
                            rpc_hub.on_peer_capabilities_ext(ext);
                        }
                        Ok(Some(ControlMessage::Ping { seq, client_ts_us })) => {
                            let _ = transport
                                .send_control(&ControlMessage::Pong {
                                    seq,
                                    client_ts_us,
                                    host_rx_us: now_unix_micros(),
                                })
                                .await;
                        }
                        Ok(Some(ControlMessage::SessionClosing { .. })) | Ok(None) => {
                            break;
                        }
                        Ok(Some(_)) => {}
                        Err(err) if is_skippable_unknown_control_error(&err) => {
                            warn!("轻量控制流跳过高版本未知控制消息：{err}");
                        }
                        Err(_) => {
                            break;
                        }
                    }
                }
            }
        }
        // 共享同一个根 `cancel`：一旦远端关闭连接，立即终止独立 Ping 协程、唤醒挂起等待并按代次移除僵尸缓存
        cancel.cancel();
        rpc_hub.fail_all("远端轻量控制连接已断开");
        let mut guard = entries.lock().unwrap_or_else(|p| p.into_inner());
        if guard
            .get(&endpoint_id)
            .is_some_and(|cur| cur.generation == generation)
        {
            guard.remove(&endpoint_id);
        }
    });
}

fn now_unix_micros() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}
