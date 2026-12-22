//! 移动端纯主控可热重绑传输枢纽（`MobileTransportHub`）：
//! - 封装 `RwLock<Arc<IrohTransportEndpoint>>` 实现 `TransportEndpoint`，无条件锁定 `accept_incoming = false`；
//! - 在移动网络切换（Wi-Fi ↔ 5G）时以原 Ed25519 私钥原地重绑全新 UDP 端点。
//!
//! @author kongweiguang

use std::{
    sync::{Arc, RwLock},
    time::{Duration, Instant},
};

use nndesk_application::{
    AppError, ShutdownDeadline,
    ports::transport::{PeerAddress, PeerTransport, RelayPolicy, TransportEndpoint},
};
use nndesk_domain::{EndpointIdentity, PeerNetEnvSnapshot};
use nndesk_transport::{CustomRelayHint, EndpointConfig, IrohTransportEndpoint};
use tokio::sync::Mutex as AsyncMutex;

/// 移动端纯主控 `EndpointConfig` 统一构造器：无条件锁定 `accept_incoming = false`！
pub fn build_viewer_only_endpoint_config(
    secret_key: [u8; 32],
    relay_policy: RelayPolicy,
    custom_hint: CustomRelayHint,
    access_key: Option<String>,
) -> EndpointConfig {
    let mut cfg = EndpointConfig::default()
        .with_secret_key(secret_key)
        .with_relay_policy(relay_policy)
        .with_custom_relay_hint(custom_hint)
        // 自建服务器访问密钥同时作为 iroh relay auth_token，与桌面端一致；
        // 只带 API 请求头不带中继鉴权会被服务端拒绝（relay denied authentication）。
        .with_relay_auth_token(access_key)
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
    /// 当前生效的自建服务器访问密钥（中继 auth_token），切网重绑时复用，避免重绑后丢鉴权。
    relay_auth_token: RwLock<Option<String>>,
    rebind_lock: AsyncMutex<()>,
}

impl MobileTransportHub {
    /// 以持久 Ed25519 节点私钥启动纯主控传输端点。
    pub async fn bind_initial(
        secret_key: [u8; 32],
        relay_policy: RelayPolicy,
        custom_hint: CustomRelayHint,
        access_key: Option<String>,
    ) -> Result<Arc<Self>, AppError> {
        let cfg =
            build_viewer_only_endpoint_config(secret_key, relay_policy, custom_hint, access_key);
        let relay_auth_token = cfg.relay_auth_token.clone();
        let endpoint = Arc::new(IrohTransportEndpoint::bind(cfg).await?);
        let local_id = endpoint.local_endpoint_id();
        Ok(Arc::new(Self {
            secret_key,
            local_id,
            active_endpoint: RwLock::new(endpoint),
            relay_auth_token: RwLock::new(relay_auth_token),
            rebind_lock: AsyncMutex::new(()),
        }))
    }

    /// 热更新自建服务器访问密钥：同步存档供切网重绑复用，并立即重绑当前端点中继鉴权。
    pub async fn set_relay_auth_token(&self, token: Option<String>) -> Result<(), AppError> {
        let normalized = token
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        let _guard = self.rebind_lock.lock().await;
        *self
            .relay_auth_token
            .write()
            .unwrap_or_else(|p| p.into_inner()) = normalized.clone();
        self.current_transport()
            .set_relay_auth_token(normalized)
            .await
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
        // hint 显式带密钥时同步存档，后续重绑不丢鉴权。
        if let Some(token) = custom_hint
            .auth_token
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            *self
                .relay_auth_token
                .write()
                .unwrap_or_else(|p| p.into_inner()) = Some(token.to_owned());
        }
        let access_key = self
            .relay_auth_token
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let mut cfg = build_viewer_only_endpoint_config(
            self.secret_key,
            relay_policy,
            custom_hint,
            access_key,
        );
        cfg.online_timeout = Duration::from_millis(1_500);
        let next = Arc::new(IrohTransportEndpoint::bind(cfg).await?);

        let prev = {
            let mut slot = self
                .active_endpoint
                .write()
                .unwrap_or_else(|p| p.into_inner());
            std::mem::replace(&mut *slot, next)
        };
        let deadline = ShutdownDeadline::from_timeout(Duration::from_secs(2));
        let _ = prev.shutdown(deadline.as_instant()).await;
        Ok(())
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
