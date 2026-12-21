//! 免视频流 Plane 0+3 轻量连接池（`LightweightTransportPool`）：
//! - 为设备详情页打开远程终端、文件传输与端口映射提供按 `endpoint_id` 异步单飞合并建链，
//!   根治同一目标并发拨号互相 `close("replaced")` 轰断在途流的竞态；
//! - 维护按 `endpoint_id` 的协议扩展能力层级记忆（`Unknown | ConfirmedV3 | ConfirmedLegacyV1`）：
//!   常规 Plane 3 工具流保持 100% 纯 v1 握手；需要确认对端扩展能力时按需单飞探测一次 `PeerCapabilitiesExt`，
//!   遇新版 v3 主机（`video_free` 按需回包）立即记忆其能力，遇 `<= v0.1.10` 旧主机断连立即记忆 `ConfirmedLegacyV1`、
//!   自动重连纯 v1 并平滑降级，后续零额外重连。
//!
//! @author kongweiguang

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use nndesk_application::{
    AppError, ShutdownDeadline, ViewerConnectRequest,
    ports::transport::{PeerAddress, PeerTransport, TransportEndpoint},
    viewer::handshake::{execute_viewer_auth, execute_viewer_stream_negotiation},
};
use nndesk_domain::{AccessMode, DeviceOs, EndpointIdentity, StreamProfile};
use nndesk_protocol::{AuthMethod, CodecCapabilities};
use tokio::sync::Mutex as AsyncMutex;
use tokio_util::sync::CancellationToken;

pub use crate::runtime::control_rpc::PeerProtocolTier;
use crate::runtime::{
    control_rpc::ControlRpcHub,
    lightweight_pump::{LightweightPumpContext, spawn_lightweight_control_pump},
};
pub use crate::runtime::{
    lightweight_pump::is_skippable_unknown_control_error,
    transport_hub::{MobileTransportHub, build_viewer_only_endpoint_config},
};

pub(crate) struct CachedLightweightConn {
    pub(crate) generation: u64,
    pub(crate) transport: Arc<dyn PeerTransport>,
    pub(crate) rpc_hub: Arc<ControlRpcHub>,
    pub(crate) cancel: CancellationToken,
}

/// 免视频流 Plane 0+3 轻量连接池（供首页直开终端、文件传输与端口映射共享复用）。
#[derive(Default)]
pub struct LightweightTransportPool {
    entries: Arc<Mutex<HashMap<EndpointIdentity, CachedLightweightConn>>>,
    inflight: Mutex<HashMap<EndpointIdentity, Arc<AsyncMutex<()>>>>,
    peer_tiers: Arc<Mutex<HashMap<EndpointIdentity, PeerProtocolTier>>>,
    v3_probe_gates: Mutex<HashMap<EndpointIdentity, Arc<AsyncMutex<()>>>>,
    next_generation: AtomicU64,
}

impl LightweightTransportPool {
    /// 创建空的轻量连接池。
    pub fn new() -> Self {
        Self::default()
    }

    /// 读取已缓存的目标被控端协议扩展能力层级。
    pub fn peer_tier(&self, endpoint_id: &EndpointIdentity) -> PeerProtocolTier {
        self.peer_tiers
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(endpoint_id)
            .cloned()
            .unwrap_or_default()
    }

    /// 更新目标被控端协议扩展能力层级（活跃视频会话收到 `PeerCapabilitiesExt` 或轻量首探完成后写入）。
    pub fn record_peer_tier(&self, endpoint_id: &EndpointIdentity, tier: PeerProtocolTier) {
        self.peer_tiers
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(endpoint_id.clone(), tier);
    }

    /// 获取或按需建立到目标主机的免视频流（`supported_codecs = []`）Plane 0+3 连接。
    pub async fn get_or_connect(
        &self,
        hub: &Arc<MobileTransportHub>,
        runtime_handle: &tokio::runtime::Handle,
        target: PeerAddress,
        auth_method: AuthMethod,
        credential: Vec<u8>,
        client_name: String,
    ) -> Result<Arc<dyn PeerTransport>, AppError> {
        let (transport, _) = self
            .get_or_connect_with_rpc(
                hub,
                runtime_handle,
                target,
                auth_method,
                credential,
                client_name,
            )
            .await?;
        Ok(transport)
    }

    /// 获取或建立免视频轻量连接，并同时返回其绑定的 `ControlRpcHub`（纯 v1 安全握手，供终端/文件等工具使用）。
    pub async fn get_or_connect_with_rpc(
        &self,
        hub: &Arc<MobileTransportHub>,
        runtime_handle: &tokio::runtime::Handle,
        target: PeerAddress,
        auth_method: AuthMethod,
        credential: Vec<u8>,
        client_name: String,
    ) -> Result<(Arc<dyn PeerTransport>, Arc<ControlRpcHub>), AppError> {
        self.get_or_connect_via_endpoint(
            hub.as_ref(),
            runtime_handle,
            target,
            auth_method,
            credential,
            client_name,
        )
        .await
    }

    /// 基于任意 `TransportEndpoint` 执行带单次惰性 v3 能力探测与 `<= v0.1.10` 自动重连保护的轻量建链：
    /// - 新版 v3+ 主机在 `video_free` 模式下收到客户端 `PeerCapabilitiesExt` 后立即回包 `PeerCapabilitiesExt`，记忆 `ConfirmedV3`；
    /// - 存量 `<= v0.1.10` 主机因未知枚举变体断开控制流时，`fail_all` 1 RTT 唤醒等待，立即记忆 `ConfirmedLegacyV1`、
    ///   驱逐旧连接并重新建立 100% 纯 v1 轻量连接返回，后续请求跳过探测零断连。
    pub async fn get_or_connect_v3_aware_via_endpoint(
        &self,
        endpoint: &dyn TransportEndpoint,
        runtime_handle: &tokio::runtime::Handle,
        target: PeerAddress,
        auth_method: AuthMethod,
        credential: Vec<u8>,
        client_name: String,
    ) -> Result<(Arc<dyn PeerTransport>, Arc<ControlRpcHub>), AppError> {
        let mut was_cached = self.contains_active(&target.endpoint_id);
        let (transport, rpc_hub) = self
            .get_or_connect_via_endpoint(
                endpoint,
                runtime_handle,
                target.clone(),
                auth_method,
                credential.clone(),
                client_name.clone(),
            )
            .await?;
        if let Some(ext) = rpc_hub.remote_capabilities_ext() {
            self.record_peer_tier(&target.endpoint_id, PeerProtocolTier::ConfirmedV3(ext));
            return Ok((transport, rpc_hub));
        }
        match self.peer_tier(&target.endpoint_id) {
            PeerProtocolTier::ConfirmedLegacyV1 => return Ok((transport, rpc_hub)),
            PeerProtocolTier::ConfirmedV3(ext) => {
                rpc_hub.on_peer_capabilities_ext(ext);
                return Ok((transport, rpc_hub));
            }
            PeerProtocolTier::Unknown => {}
        }

        let probe_gate = Self::acquire_gate(&self.v3_probe_gates, &target.endpoint_id);
        let probe_guard = probe_gate.lock().await;
        let outcome = async {
            let mut cur_tr = transport;
            let mut cur_hub = rpc_hub;
            for _attempt in 0..2 {
                if cur_hub.is_closed() {
                    was_cached = false;
                    let (tr, hub) = self
                        .get_or_connect_via_endpoint(
                            endpoint,
                            runtime_handle,
                            target.clone(),
                            auth_method,
                            credential.clone(),
                            client_name.clone(),
                        )
                        .await?;
                    cur_tr = tr;
                    cur_hub = hub;
                }
                if let Some(ext) = cur_hub.remote_capabilities_ext() {
                    self.record_peer_tier(&target.endpoint_id, PeerProtocolTier::ConfirmedV3(ext));
                    return Ok((cur_tr, cur_hub));
                }
                match self.peer_tier(&target.endpoint_id) {
                    PeerProtocolTier::ConfirmedLegacyV1 => return Ok((cur_tr, cur_hub)),
                    PeerProtocolTier::ConfirmedV3(ext) => {
                        cur_hub.on_peer_capabilities_ext(ext);
                        return Ok((cur_tr, cur_hub));
                    }
                    PeerProtocolTier::Unknown => {}
                }

                let probe_msg =
                    crate::runtime::control_rpc::mobile_viewer_capabilities_ext().to_message();
                let send_ok = cur_tr.send_control(&probe_msg).await.is_ok();
                if send_ok
                    && let Some(ext) = cur_hub
                        .wait_peer_capabilities_ext(Duration::from_millis(500))
                        .await
                {
                    self.record_peer_tier(&target.endpoint_id, PeerProtocolTier::ConfirmedV3(ext));
                    return Ok((cur_tr, cur_hub));
                }
                if !send_ok || cur_hub.is_closed() {
                    self.evict(&target.endpoint_id).await;
                    if was_cached {
                        // 复用旧缓存连接时断流：不能草率将新版主机误锁为 LegacyV1，重连全新连接再确认一次
                        was_cached = false;
                        continue;
                    }
                    self.record_peer_tier(&target.endpoint_id, PeerProtocolTier::ConfirmedLegacyV1);
                    return self
                        .get_or_connect_via_endpoint(
                            endpoint,
                            runtime_handle,
                            target.clone(),
                            auth_method,
                            credential.clone(),
                            client_name.clone(),
                        )
                        .await;
                }
                // 连接仍然存活但对端忽略了 PeerCapabilitiesExt：不重连，直接按无扩展能力返回
                return Ok((cur_tr, cur_hub));
            }
            Ok((cur_tr, cur_hub))
        }
        .await;
        drop(probe_guard);
        Self::cleanup_gate_if_idle(&self.v3_probe_gates, &target.endpoint_id, &probe_gate);
        outcome
    }

    /// 基于任意 `TransportEndpoint` 执行按 `endpoint_id` 单飞合并的轻量连接获取或拨号。
    pub async fn get_or_connect_via_endpoint(
        &self,
        endpoint: &dyn TransportEndpoint,
        runtime_handle: &tokio::runtime::Handle,
        target: PeerAddress,
        auth_method: AuthMethod,
        credential: Vec<u8>,
        client_name: String,
    ) -> Result<(Arc<dyn PeerTransport>, Arc<ControlRpcHub>), AppError> {
        if let Some(existing) = self.lookup_active(&target.endpoint_id) {
            return Ok(existing);
        }

        let gate = Self::acquire_gate(&self.inflight, &target.endpoint_id);
        let singleflight_guard = gate.lock().await;
        let result = self
            .connect_under_endpoint_gate(
                endpoint,
                runtime_handle,
                target.clone(),
                auth_method,
                credential,
                client_name,
            )
            .await;
        drop(singleflight_guard);
        Self::cleanup_gate_if_idle(&self.inflight, &target.endpoint_id, &gate);
        result
    }

    fn lookup_active(
        &self,
        endpoint_id: &EndpointIdentity,
    ) -> Option<(Arc<dyn PeerTransport>, Arc<ControlRpcHub>)> {
        self.entries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(endpoint_id)
            .filter(|c| !c.cancel.is_cancelled())
            .map(|c| (Arc::clone(&c.transport), Arc::clone(&c.rpc_hub)))
    }

    fn acquire_gate(
        map: &Mutex<HashMap<EndpointIdentity, Arc<AsyncMutex<()>>>>,
        endpoint_id: &EndpointIdentity,
    ) -> Arc<AsyncMutex<()>> {
        let mut guard = map.lock().unwrap_or_else(|p| p.into_inner());
        Arc::clone(
            guard
                .entry(endpoint_id.clone())
                .or_insert_with(|| Arc::new(AsyncMutex::new(()))),
        )
    }

    fn cleanup_gate_if_idle(
        map: &Mutex<HashMap<EndpointIdentity, Arc<AsyncMutex<()>>>>,
        endpoint_id: &EndpointIdentity,
        gate: &Arc<AsyncMutex<()>>,
    ) {
        let mut guard = map.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(mapped) = guard.get(endpoint_id)
            && Arc::ptr_eq(mapped, gate)
            && Arc::strong_count(gate) == 2
        {
            guard.remove(endpoint_id);
        }
    }

    async fn connect_under_endpoint_gate(
        &self,
        endpoint: &dyn TransportEndpoint,
        runtime_handle: &tokio::runtime::Handle,
        target: PeerAddress,
        auth_method: AuthMethod,
        credential: Vec<u8>,
        client_name: String,
    ) -> Result<(Arc<dyn PeerTransport>, Arc<ControlRpcHub>), AppError> {
        if let Some(existing) = self.lookup_active(&target.endpoint_id) {
            return Ok(existing);
        }

        let deadline = ShutdownDeadline::from_timeout(Duration::from_secs(12));
        let conn = endpoint
            .connect(target.clone(), deadline.as_instant())
            .await?;
        let transport: Arc<dyn PeerTransport> = Arc::from(conn);

        let mut caps = CodecCapabilities::baseline();
        caps.supported_codecs.clear();
        caps.supports_yuv444 = false;
        caps.supports_hdr10 = false;
        caps.supports_opus_audio = true;
        caps.supports_true_opus = true;

        let mut profile = StreamProfile::balanced();
        profile.audio_enabled = false;
        profile.clipboard_sync = false;

        let req = ViewerConnectRequest {
            target: target.clone(),
            device_id: None,
            access_mode: AccessMode::FullControl,
            profile,
            auth_method,
            credential,
            capabilities: caps,
            client_name,
            // 严格传 DeviceOs::Unknown 保证与存量桌面端 postcard v3 100% 线缆兼容
            client_os: DeviceOs::Unknown,
        };

        if let Err(err) = execute_viewer_auth(&transport, &req, deadline).await {
            let _ = transport.close("auth failed", deadline.as_instant()).await;
            return Err(err);
        }
        let bootstrap = match execute_viewer_stream_negotiation(&transport, &req, deadline).await {
            Ok(b) => b,
            Err(err) => {
                let _ = transport
                    .close("negotiation failed", deadline.as_instant())
                    .await;
                return Err(err);
            }
        };

        let generation = self.next_generation.fetch_add(1, Ordering::Relaxed);
        let cancel = CancellationToken::new();
        let rpc_hub = Arc::new(ControlRpcHub::new());
        if let Some(ext) = bootstrap.remote_capabilities_ext {
            self.record_peer_tier(
                &target.endpoint_id,
                PeerProtocolTier::ConfirmedV3(ext.clone()),
            );
            rpc_hub.on_peer_capabilities_ext(ext);
            let _ = transport
                .send_control(
                    &crate::runtime::control_rpc::mobile_viewer_capabilities_ext().to_message(),
                )
                .await;
        } else if let PeerProtocolTier::ConfirmedV3(cached_ext) =
            self.peer_tier(&target.endpoint_id)
        {
            // 已确认支持 v3 的节点重连轻量通道时预填能力并刷新一次实时软硬编快照
            rpc_hub.on_peer_capabilities_ext(cached_ext);
            let _ = transport
                .send_control(
                    &crate::runtime::control_rpc::mobile_viewer_capabilities_ext().to_message(),
                )
                .await;
        }

        let replaced = self
            .entries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(
                target.endpoint_id.clone(),
                CachedLightweightConn {
                    generation,
                    transport: Arc::clone(&transport),
                    rpc_hub: Arc::clone(&rpc_hub),
                    cancel: cancel.clone(),
                },
            );
        if let Some(prev) = replaced {
            prev.cancel.cancel();
            prev.rpc_hub.fail_all("轻量连接已被新连接替换");
            let prev_transport = prev.transport;
            runtime_handle.spawn(async move {
                let d = ShutdownDeadline::from_timeout(Duration::from_secs(1));
                let _ = prev_transport.close("replaced", d.as_instant()).await;
            });
        }

        spawn_lightweight_control_pump(
            runtime_handle,
            LightweightPumpContext {
                entries: Arc::clone(&self.entries),
                peer_tiers: Arc::clone(&self.peer_tiers),
                endpoint_id: target.endpoint_id,
                generation,
                transport: Arc::clone(&transport),
                rpc_hub: Arc::clone(&rpc_hub),
                cancel,
            },
        );

        Ok((transport, rpc_hub))
    }

    /// 检查池中当前是否持有到指定目标节点的存活轻量连接。
    pub fn contains_active(&self, endpoint_id: &EndpointIdentity) -> bool {
        self.entries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(endpoint_id)
            .is_some_and(|c| !c.cancel.is_cancelled())
    }

    /// 驱逐并关闭指定目标节点的缓存轻量连接。
    pub async fn evict(&self, endpoint_id: &EndpointIdentity) {
        let removed = self
            .entries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(endpoint_id);
        if let Some(item) = removed {
            item.cancel.cancel();
            item.rpc_hub.fail_all("轻量连接已驱逐重连");
            let deadline = ShutdownDeadline::from_timeout(Duration::from_secs(1));
            let _ = item
                .transport
                .close("evict lightweight conn", deadline.as_instant())
                .await;
        }
    }

    /// 驱逐并关闭全部缓存的轻量连接（用于切网重绑或退出应用）。
    pub async fn clear_all(&self) {
        let drained: Vec<CachedLightweightConn> = {
            let mut guard = self.entries.lock().unwrap_or_else(|p| p.into_inner());
            guard.drain().map(|(_, v)| v).collect()
        };
        for item in drained {
            item.cancel.cancel();
            item.rpc_hub.fail_all("轻量连接池已清空");
            let deadline = ShutdownDeadline::from_timeout(Duration::from_secs(1));
            let _ = item
                .transport
                .close("pool cleared", deadline.as_instant())
                .await;
        }
    }
}
