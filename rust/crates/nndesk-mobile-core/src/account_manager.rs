//! 移动端自建服务器账号会话管理与受控主机同步协调器（`MobileAccountManager`）：
//! - 通过 `EncryptedSecretVault` 加密保存与恢复 Bearer Token 及 QAD 证书固定信息；
//! - 登录/同步时自动上报 `os = "ios" | "android", role = "controller"`（遇旧版服务端 400 平滑降级）；
//! - 设备列表同步、过滤与 Vault 凭据持久化辅助逻辑拆入 `account_manager/device_sync.rs`，保持单文件 <= 490 行。
//!
//! @author kongweiguang

mod device_sync;

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

use nndesk_application::ports::{storage::SecretVault, transport::PeerAddress};
use nndesk_domain::{Device, EndpointIdentity};
use nndesk_infrastructure::{EncryptedSecretVault, SqliteDeviceRepository};
use nndesk_transport::CustomRelayHint;
use serde::{Deserialize, Serialize};

use crate::{
    error::MobileError,
    server_client::{MobileServerClient, parse_pem_certs_to_der},
    types::{MobileAccountSnapshot, MobileServerProbe},
};

pub(super) const MOBILE_ACCOUNT_VAULT_KEY: &str = "nndesk/mobile/account/session/v1";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct StoredMobileAccount {
    pub(super) server_url: String,
    pub(super) username: String,
    pub(super) token: String,
    pub(super) relay_url: Option<String>,
    #[serde(default)]
    pub(super) relay_quic_port: Option<u16>,
    #[serde(default)]
    pub(super) relay_stun_ports: Option<[u16; 2]>,
    #[serde(default)]
    pub(super) relay_quic_cert_pem: Option<String>,
    #[serde(default)]
    pub(super) legacy_server_mode: bool,
    #[serde(default)]
    pub(super) synced_host_count: usize,
    #[serde(default)]
    pub(super) last_synced_unix_secs: Option<i64>,
    #[serde(default)]
    pub(super) trusted_host_endpoints: Vec<String>,
}

#[derive(Default)]
pub(super) struct AccountMemoryState {
    pub(super) session: Option<StoredMobileAccount>,
    pub(super) discovered_relay_url: Option<String>,
    pub(super) discovered_quic_port: Option<u16>,
    pub(super) discovered_stun_ports: Option<[u16; 2]>,
    pub(super) discovered_cert_pem: Option<String>,
    pub(super) last_synced_unix_secs: Option<i64>,
    pub(super) synced_host_count: usize,
    pub(super) legacy_server_mode: bool,
    pub(super) peer_hints: HashMap<String, PeerAddress>,
    pub(super) trusted_host_endpoints: HashSet<String>,
    /// 只读同步的账号主机列表（内存态，不落本地设备库）。
    pub(super) synced_devices: Vec<Device>,
    /// 会话/同步态代次：登录、退出、清同步态时递增。
    /// 在途同步开始时捕获代次，写回前校验，旧账号结果不进新会话。
    pub(super) state_generation: u64,
}

/// 旧版健康接口仅通告单一 QAD 端口，迁移为绑定当前中继 URL 的逐中继状态；
/// 端口缺失保持 `Unknown`，避免把旧服务端未声明误判为显式关闭。
fn apply_legacy_qad(hint: &mut CustomRelayHint, relay_url: Option<&str>, port: Option<u16>) {
    let Some(url) = relay_url.map(str::trim).filter(|url| !url.is_empty()) else {
        return;
    };
    let Some(port) = port else {
        return;
    };
    let host = reqwest::Url::parse(url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_owned))
        .unwrap_or_else(|| url.to_owned());
    hint.set_qad_configured(url, &host, port);
}

/// 移动端账号同步与云端节点寻址提示协调器。
pub struct MobileAccountManager {
    pub(super) api: MobileServerClient,
    pub(super) vault: Arc<EncryptedSecretVault>,
    pub(super) device_repo: Arc<SqliteDeviceRepository>,
    pub(super) local_endpoint: EndpointIdentity,
    pub(super) client_os: String,
    pub(super) state: Mutex<AccountMemoryState>,
    /// 同步单飞锁：并发同步串行执行，避免后发先至互相覆盖。
    pub(super) sync_lock: tokio::sync::Mutex<()>,
    /// Vault 落盘锁：串行化「代次校验+写回」与登录/退出落盘，防旧会话凭据复活。
    pub(super) persist_lock: tokio::sync::Mutex<()>,
}

impl MobileAccountManager {
    /// 创建绑定指定主控操作系统标签（`"ios"` 或 `"android"`）的账号管理器实例。
    pub fn new(
        vault: Arc<EncryptedSecretVault>,
        device_repo: Arc<SqliteDeviceRepository>,
        local_endpoint: EndpointIdentity,
        client_os: String,
    ) -> Result<Self, MobileError> {
        Ok(Self {
            api: MobileServerClient::new(&[])?,
            vault,
            device_repo,
            local_endpoint,
            client_os,
            state: Mutex::new(AccountMemoryState::default()),
            sync_lock: tokio::sync::Mutex::new(()),
            persist_lock: tokio::sync::Mutex::new(()),
        })
    }

    /// 冷启动阶段直接从加密保险库读取上次已登录账号缓存的自建中继 URL 与 QAD 证书固定提示，
    /// 供 `MobileTransportHub::bind_initial` 在首次绑定 UDP 端点前注入，避免冷启动首轮 QAD TLS 握手失败。
    /// 冷启动按缓存的中继地址还原 STUN 提示，兼容缺少端口的旧账号记录。
    pub(crate) async fn load_cached_relay_from_vault(
        vault: &EncryptedSecretVault,
    ) -> (Option<String>, CustomRelayHint) {
        let Ok(Some(raw)) = vault.load_secret(MOBILE_ACCOUNT_VAULT_KEY).await else {
            return (None, CustomRelayHint::default());
        };
        let Ok(stored) = serde_json::from_slice::<StoredMobileAccount>(&raw) else {
            return (None, CustomRelayHint::default());
        };
        let mut hint =
            CustomRelayHint::from_stun_ports(stored.relay_url.as_deref(), stored.relay_stun_ports);
        hint.extra_root_certs_der = parse_pem_certs_to_der(stored.relay_quic_cert_pem.as_deref());
        apply_legacy_qad(
            &mut hint,
            stored.relay_url.as_deref(),
            stored.relay_quic_port,
        );
        (stored.relay_url, hint)
    }

    /// 冷启动阶段从加密保险库同步预热已保存的账号登录态与上次校验通过的同账号免密主机集合（零网络 I/O）。
    /// 在同一状态锁下恢复中继地址和端口，保持离线时的提示一致。
    pub async fn hydrate_cached_session_from_vault(&self) -> bool {
        let Ok(Some(raw)) = self.vault.load_secret(MOBILE_ACCOUNT_VAULT_KEY).await else {
            return false;
        };
        let Ok(stored) = serde_json::from_slice::<StoredMobileAccount>(&raw) else {
            let _ = self.vault.delete_secret(MOBILE_ACCOUNT_VAULT_KEY).await;
            return false;
        };
        let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        guard.discovered_relay_url = stored.relay_url.clone();
        guard.discovered_quic_port = stored.relay_quic_port;
        guard.discovered_stun_ports = stored.relay_stun_ports;
        guard.discovered_cert_pem = stored.relay_quic_cert_pem.clone();
        guard.legacy_server_mode = stored.legacy_server_mode;
        guard.synced_host_count = stored.synced_host_count;
        guard.last_synced_unix_secs = stored.last_synced_unix_secs;
        guard.trusted_host_endpoints.clear();
        if !stored.legacy_server_mode {
            for ep in &stored.trusted_host_endpoints {
                if let Ok(parsed) = EndpointIdentity::parse(ep) {
                    guard
                        .trusted_host_endpoints
                        .insert(parsed.as_str().to_owned());
                }
            }
        }
        guard.session = Some(stored);
        guard.state_generation = guard.state_generation.wrapping_add(1);
        true
    }

    /// 启动时从加密保险库静默恢复并校验已保存的账号会话、刷新 `/api/v1/health` 证书固定元数据并写回保险库。
    pub async fn restore_and_verify_saved_session(&self) -> bool {
        let existing = {
            let guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            guard.session.clone()
        };
        let stored = match existing {
            Some(sess) => sess,
            None => {
                if !self.hydrate_cached_session_from_vault().await {
                    return false;
                }
                let guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
                let Some(sess) = guard.session.clone() else {
                    return false;
                };
                sess
            }
        };
        let client = self.client_for_current_certs();
        match client.me(&stored.server_url, &stored.token).await {
            Ok(_) => {
                if let Ok((health, _)) = client.health(&stored.server_url).await {
                    self.record_health_metadata_and_persist(&health, Some(&stored.server_url))
                        .await;
                }
                true
            }
            Err(MobileError::AuthFailed { .. }) => {
                let still_same_token = {
                    let guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
                    guard
                        .session
                        .as_ref()
                        .is_some_and(|cur| cur.token == stored.token)
                };
                if still_same_token {
                    let _ = self.clear_local_session().await;
                }
                false
            }
            Err(_) => false,
        }
    }

    /// 若当前已登录自建服，尽力拉取最新 `/api/v1/health` 并将变更的中继 QAD 元数据持久化至保险库。
    pub async fn refresh_health_metadata_if_signed_in(&self) {
        let server_url = {
            let guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            guard.session.as_ref().map(|s| s.server_url.clone())
        };
        let Some(server_url) = server_url else {
            return;
        };
        let client = self.client_for_current_certs();
        if let Ok((health, _)) = client.health(&server_url).await {
            self.record_health_metadata_and_persist(&health, Some(&server_url))
                .await;
        }
    }

    /// 返回当前账号登录与同步状态只读快照。
    pub fn snapshot(&self) -> MobileAccountSnapshot {
        let guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let Some(sess) = &guard.session else {
            return MobileAccountSnapshot::default();
        };
        let mode_note = if guard.legacy_server_mode {
            "兼容旧服只读列表"
        } else {
            "同账号免密已就绪"
        };
        MobileAccountSnapshot {
            signed_in: true,
            username: Some(sess.username.clone()),
            server_url: sess.server_url.clone(),
            sync_summary: format!("已同步 {} 台电脑 · {}", guard.synced_host_count, mode_note),
            synced_host_count: guard.synced_host_count as i32,
            last_synced_unix_secs: guard.last_synced_unix_secs,
            advertised_relay_url: sess
                .relay_url
                .clone()
                .or_else(|| guard.discovered_relay_url.clone()),
            relay_quic_port: sess
                .relay_quic_port
                .or(guard.discovered_quic_port)
                .map(i32::from),
        }
    }

    /// 查询当前账号是否处于兼容旧版服务端的只读列表降级模式。
    pub fn is_legacy_server_mode(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .legacy_server_mode
    }

    /// 提取自建服务器通告的自定义中继 URL 与 QAD 证书提示，供 Iroh 端点热切换使用。
    /// STUN 域名留给端点绑定时解析，避免在账号状态锁内等待 DNS。
    pub fn advertised_custom_relay(&self) -> (Option<String>, CustomRelayHint) {
        let guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let (relay_url, stun_ports) = if let Some(url) = &guard.discovered_relay_url {
            (Some(url.clone()), guard.discovered_stun_ports)
        } else if let Some(session) = &guard.session {
            (session.relay_url.clone(), session.relay_stun_ports)
        } else {
            (None, None)
        };
        let quic_port = guard
            .discovered_quic_port
            .or_else(|| guard.session.as_ref().and_then(|s| s.relay_quic_port));
        let cert_pem = guard.discovered_cert_pem.as_deref().or_else(|| {
            guard
                .session
                .as_ref()
                .and_then(|s| s.relay_quic_cert_pem.as_deref())
        });
        let mut hint = CustomRelayHint::from_stun_ports(relay_url.as_deref(), stun_ports);
        hint.extra_root_certs_der = parse_pem_certs_to_der(cert_pem);
        apply_legacy_qad(&mut hint, relay_url.as_deref(), quic_port);
        (relay_url, hint)
    }

    /// 查询某远端节点是否属于当前已登录账号下的受信任主机，以及其云端缓存寻址提示。
    pub fn lookup_peer_context(&self, endpoint_id: &str) -> (Option<PeerAddress>, bool) {
        let guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let hint = guard.peer_hints.get(endpoint_id).cloned();
        let trusted = guard.session.is_some()
            && !guard.legacy_server_mode
            && guard.trusted_host_endpoints.contains(endpoint_id);
        (hint, trusted)
    }

    /// 只读同步的账号主机列表（内存态）。
    pub fn synced_devices(&self) -> Vec<Device> {
        self.state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .synced_devices
            .clone()
    }

    /// 按确定性 device_id 查同步列表主机（改名/收藏/删除走本地覆盖名单时判定归属）。
    pub fn synced_device_by_id(&self, device_id: &str) -> Option<Device> {
        self.state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .synced_devices
            .iter()
            .find(|d| d.id.to_string() == device_id)
            .cloned()
    }

    /// 清空同步态但保留登录会话（访问密钥变更/清空时用）：
    /// 递增代次使在途旧同步结果作废，旧主机/信任/提示不残留。
    pub fn clear_synced_state(&self) {
        let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        guard.state_generation = guard.state_generation.wrapping_add(1);
        guard.synced_devices.clear();
        guard.peer_hints.clear();
        guard.trusted_host_endpoints.clear();
        guard.synced_host_count = 0;
        guard.last_synced_unix_secs = None;
        guard.legacy_server_mode = false;
    }

    /// 按缓存 endpoint 查同步列表里的自定义 ID（连接前重新解析用）。
    pub fn synced_alias_for_endpoint(&self, endpoint_id: &str) -> Option<String> {
        self.state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .synced_devices
            .iter()
            .find(|d| d.endpoint_id.as_str() == endpoint_id)
            .and_then(|d| d.custom_alias.clone())
    }

    /// 探测自建服务器 `/api/v1/health` 连通性与延迟，并缓存及按需持久化发现的中继证书提示。
    pub async fn probe_server(&self, server_url: &str) -> Result<MobileServerProbe, MobileError> {
        let normalized = MobileServerClient::normalize_base_url(server_url)?;
        let client = self.client_for_current_certs();
        let (health, latency_ms) = client.health(&normalized).await?;
        self.record_health_metadata_and_persist(&health, Some(&normalized))
            .await;
        let relay_status = match (&health.relay_url, health.relay_quic_port) {
            (Some(url), Some(port)) => format!("中继就绪：{url}（QAD UDP {port}）"),
            (Some(url), None) => format!("中继就绪：{url}"),
            (None, _) => "纯目录模式（未开启内嵌中继）".to_owned(),
        };
        Ok(MobileServerProbe {
            latency_ms: latency_ms.min(i32::MAX as u32) as i32,
            server_version: health.version,
            registration_mode: health.registration_mode,
            relay_status,
            relay_url: health.relay_url,
            relay_quic_port: health.relay_quic_port.map(i32::from),
        })
    }

    /// 登录自建服账号并持久化令牌与中继证书提示。
    pub async fn authenticate_login(
        &self,
        server_url: &str,
        username: &str,
        password: &str,
    ) -> Result<(), MobileError> {
        let clean_url = MobileServerClient::normalize_base_url(server_url)?;
        let client = self.client_for_current_certs();
        let auth = client.login_account(&clean_url, username, password).await?;
        self.finish_authenticate_and_persist(&clean_url, auth).await
    }

    /// 注册自建服新账号并持久化令牌与中继证书提示。
    pub async fn authenticate_register(
        &self,
        server_url: &str,
        username: &str,
        password: &str,
        invite_code: Option<&str>,
    ) -> Result<(), MobileError> {
        let clean_url = MobileServerClient::normalize_base_url(server_url)?;
        let client = self.client_for_current_certs();
        let auth = client
            .register_account(&clean_url, username, password, invite_code)
            .await?;
        self.finish_authenticate_and_persist(&clean_url, auth).await
    }

    /// 退出账号登录：先调用 `DELETE /api/v1/devices/{local_endpoint}` 撤销服务端免密信任白名单，
    /// 再吊销 Bearer 令牌并清除本地 `EncryptedSecretVault` 凭据。
    pub async fn logout(&self) -> Result<(), MobileError> {
        let maybe_sess = {
            let guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            guard.session.clone()
        };
        if let Some(sess) = maybe_sess {
            let client = self.client_for_current_certs();
            let _ = client
                .delete_device(&sess.server_url, &sess.token, self.local_endpoint.as_str())
                .await;
            let _ = client.logout(&sess.server_url, &sess.token).await;
        }
        self.clear_local_session().await?;
        Ok(())
    }
}
