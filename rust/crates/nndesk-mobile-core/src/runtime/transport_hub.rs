//! 移动端纯主控可热重绑传输枢纽（`MobileTransportHub`）：
//! - 封装 `RwLock<Arc<IrohTransportEndpoint>>` 实现 `TransportEndpoint`，无条件锁定 `accept_incoming = false`；
//! - 在移动网络切换（Wi-Fi ↔ 5G）时以原 Ed25519 私钥原地重绑全新 UDP 端点。
//!
//! @author kongweiguang

use std::{
    sync::{Arc, Mutex, RwLock},
    time::{Duration, Instant},
};

use nndesk_application::{
    AppError, ShutdownDeadline,
    ports::transport::{PeerAddress, PeerTransport, RelayPolicy, TransportEndpoint},
};
use nndesk_domain::{EndpointIdentity, NatTopologyKind, PeerNetEnvSnapshot};
use nndesk_transport::{
    CustomRelayHint, EndpointConfig, IrohTransportEndpoint, detect_local_network_env,
    probe_stun_topology,
};
use tokio::sync::Mutex as AsyncMutex;

/// 移动端纯主控 `EndpointConfig` 统一构造器：无条件锁定 `accept_incoming = false`！
pub fn build_viewer_only_endpoint_config(
    secret_key: [u8; 32],
    relay_policy: RelayPolicy,
    custom_hint: CustomRelayHint,
) -> EndpointConfig {
    let mut cfg = EndpointConfig::default()
        .with_secret_key(secret_key)
        .with_relay_policy(relay_policy)
        .with_custom_relay_hint(custom_hint)
        .with_online_timeout(Duration::from_millis(2_500))
        .with_strict_online_check(false);
    cfg.accept_incoming = false;
    cfg
}

/// 支持 Wi-Fi ↔ 5G 无缝热重绑的移动端传输枢纽（实现 `TransportEndpoint`）。
pub struct MobileTransportHub {
    secret_key: [u8; 32],
    local_id: EndpointIdentity,
    active_endpoint: RwLock<Arc<IrohTransportEndpoint>>,
    latest_probed_nat: Mutex<Option<NatTopologyKind>>,
    rebind_lock: AsyncMutex<()>,
}

impl MobileTransportHub {
    /// 以持久 Ed25519 节点私钥启动纯主控传输端点。
    pub async fn bind_initial(
        secret_key: [u8; 32],
        relay_policy: RelayPolicy,
        custom_hint: CustomRelayHint,
    ) -> Result<Arc<Self>, AppError> {
        let cfg = build_viewer_only_endpoint_config(secret_key, relay_policy, custom_hint);
        let endpoint = Arc::new(IrohTransportEndpoint::bind(cfg).await?);
        let local_id = endpoint.local_endpoint_id();
        Ok(Arc::new(Self {
            secret_key,
            local_id,
            active_endpoint: RwLock::new(endpoint),
            latest_probed_nat: Mutex::new(None),
            rebind_lock: AsyncMutex::new(()),
        }))
    }

    /// 返回当前活跃的底层 `IrohTransportEndpoint` 引用。
    pub fn current_transport(&self) -> Arc<IrohTransportEndpoint> {
        self.active_endpoint
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// 采样当前本机 `PeerAddress`（含直连 IP 与活跃中继 URL）。
    pub fn local_peer_address(&self) -> PeerAddress {
        self.current_transport()
            .local_peer_address()
            .unwrap_or_else(|_| PeerAddress::from_endpoint(self.local_id.clone()))
    }

    /// 返回可读中继连接诊断摘要。
    pub fn relay_summary(&self) -> String {
        let snap = self.current_transport().relay_connection_snapshot();
        match (snap.connected, snap.home_relay_url) {
            (true, Some(url)) => format!(
                "connected ({url}, pub_addrs={})",
                snap.observed_public_addrs
            ),
            (false, Some(url)) => format!("reconnecting ({url})"),
            _ => format!("direct/minimal (pub_addrs={})", snap.observed_public_addrs),
        }
    }

    /// 响应网络切换或中继策略变更：以完全相同的 `secret_key` 绑定新 UDP 套接字。
    pub async fn force_rebind(
        &self,
        relay_policy: RelayPolicy,
        custom_hint: CustomRelayHint,
    ) -> Result<(), AppError> {
        let _guard = self.rebind_lock.lock().await;
        let mut cfg = build_viewer_only_endpoint_config(self.secret_key, relay_policy, custom_hint);
        cfg.online_timeout = Duration::from_millis(1_500);
        let next = Arc::new(IrohTransportEndpoint::bind(cfg).await?);

        let prev = {
            let mut slot = self
                .active_endpoint
                .write()
                .unwrap_or_else(|p| p.into_inner());
            std::mem::replace(&mut *slot, next)
        };
        *self
            .latest_probed_nat
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
        let deadline = ShutdownDeadline::from_timeout(Duration::from_secs(2));
        let _ = prev.shutdown(deadline.as_instant()).await;
        Ok(())
    }

    /// 异步实时采样本机网卡/TUN/代理环境，并在 `force_live_stun == true` 或当前尚未获知 NAT 类型时
    /// 并发执行有界四服异源 STUN 探测（离线/DNS/Fake-IP 诚实返回 `Unknown`，绝不误报 `UdpBlocked`）。
    pub async fn sample_fresh_local_net_env(
        &self,
        force_live_stun: bool,
    ) -> (PeerNetEnvSnapshot, bool) {
        let endpoint_nat = self.current_transport().cached_nat_topology().into_domain();
        let cached_probed = *self
            .latest_probed_nat
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let known_nat = cached_probed.unwrap_or(endpoint_nat);
        let run_stun = force_live_stun || known_nat == NatTopologyKind::Unknown;

        let net_env_fut = tokio::task::spawn_blocking(detect_local_network_env);
        let stun_fut = async {
            if run_stun {
                // `probe_stun_topology()` 在 UDP 受阻路径需经历 DNS(320ms)+STUN(620ms)+TCP二次确认(350ms)=1290ms，
                // 外层预留 2400ms 裕量，防止真实 UDP 受阻网络被过紧超时截断误判。
                tokio::time::timeout(Duration::from_millis(2_400), probe_stun_topology())
                    .await
                    .ok()
            } else {
                None
            }
        };
        let (net_res, stun_res) = tokio::join!(net_env_fut, stun_fut);
        let net_probe = net_res.unwrap_or_default();
        let (nat_kind, probed) = match stun_res {
            Some(report) => {
                let nat = report.topology.into_domain();
                *self
                    .latest_probed_nat
                    .lock()
                    .unwrap_or_else(|p| p.into_inner()) = Some(nat);
                (nat, true)
            }
            None if force_live_stun => (NatTopologyKind::Unknown, false),
            None => (known_nat, known_nat != NatTopologyKind::Unknown),
        };

        (
            PeerNetEnvSnapshot {
                nat_kind,
                has_global_ipv6: net_probe.has_global_ipv6,
                tun_interface: net_probe.tun_interface,
                proxy_detected: net_probe.proxy_detected,
                hw_encode: false,
                capture_backend: String::new(),
                missing_permissions: Vec::new(),
            },
            probed,
        )
    }
}

#[async_trait::async_trait]
impl TransportEndpoint for MobileTransportHub {
    fn local_endpoint_id(&self) -> EndpointIdentity {
        self.local_id.clone()
    }

    fn local_direct_addrs(&self) -> Vec<String> {
        <IrohTransportEndpoint as TransportEndpoint>::local_direct_addrs(
            self.current_transport().as_ref(),
        )
    }

    fn local_net_env_snapshot(&self) -> PeerNetEnvSnapshot {
        <IrohTransportEndpoint as TransportEndpoint>::local_net_env_snapshot(
            self.current_transport().as_ref(),
        )
    }

    async fn apply_relay_policy(&self, policy: RelayPolicy) -> Result<(), AppError> {
        let current = self.current_transport();
        // 保留当前已生效的自定义 QAD 端口与证书固定提示，避免经由 trait 方法更新策略时清空 CustomRelayHint。
        let preserved_hint = if matches!(policy, RelayPolicy::Custom(_)) {
            current.custom_relay_hint()
        } else {
            CustomRelayHint::default()
        };
        current
            .apply_relay_policy_with_hint(policy, preserved_hint)
            .await
    }

    async fn connect(
        &self,
        target: PeerAddress,
        deadline: Instant,
    ) -> Result<Box<dyn PeerTransport>, AppError> {
        self.current_transport().connect(target, deadline).await
    }

    async fn accept(&self) -> Result<Box<dyn PeerTransport>, AppError> {
        Err(AppError::PermissionDenied(
            "移动端纯主控节点严格禁用入站被控连接 (accept_incoming = false)".to_owned(),
        ))
    }

    async fn shutdown(&self, deadline: Instant) -> Result<(), AppError> {
        self.current_transport().shutdown(deadline).await
    }
}
