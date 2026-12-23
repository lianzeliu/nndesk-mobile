//! `MobileAccountManager` 受控主机同步、过滤入库与加密 Vault 凭据持久化辅助实现（从 `account_manager.rs` 拆出以保持单文件 <= 490 行）。
//!
//! @author kongweiguang

use chrono::Utc;
use nndesk_application::ports::{storage::SecretVault, transport::PeerAddress};
use nndesk_domain::{Device, DeviceDiscoverySource, DeviceOs, DeviceStatus, EndpointIdentity};

use super::{
    AccountMemoryState, MOBILE_ACCOUNT_VAULT_KEY, MobileAccountManager, StoredMobileAccount,
};
use crate::{
    error::MobileError,
    server_client::{
        ControllerRegisterOutcome, MobileServerClient, RegisterControllerRequest, ServerAuthDto,
        ServerDeviceDto, ServerHealthDto, parse_pem_certs_to_der,
    },
    types::default_mobile_device_name,
};

impl MobileAccountManager {
    /// 手动刷新本机主控绑定与账号名下电脑列表。
    /// 单飞串行 + 代次校验：同步途中换账号/退出/清密钥，旧结果整批丢弃，不进新会话。
    pub async fn sync_devices_internal(
        &self,
        device_name: &str,
        local_addr: &PeerAddress,
    ) -> Result<(), MobileError> {
        let _singleflight = self.sync_lock.lock().await;
        let (stored, generation) = {
            let guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            let session = guard
                .session
                .clone()
                .ok_or_else(|| MobileError::AuthFailed {
                    reason: "尚未登录自建服务器账号".to_owned(),
                })?;
            (session, guard.state_generation)
        };
        let client = self.client_for_current_certs();
        if client.access_key().is_none() {
            // 未填访问密钥：不注册/同步，避免空密钥被服务端拒刷屏；填好密钥保存后自动恢复。
            // 中继侧同理：transport 对 Custom 策略+空 token 不连中继（桌面 companion 修复）。
            return Err(MobileError::AuthFailed {
                reason: "未配置访问密钥，已跳过设备同步（填好密钥后自动同步）".to_owned(),
            });
        }
        let outcome = client
            .register_controller_device(
                &stored.server_url,
                &stored.token,
                &RegisterControllerRequest {
                    endpoint_id: self.local_endpoint.as_str().to_owned(),
                    name: if device_name.trim().is_empty() {
                        default_mobile_device_name(&self.client_os).to_owned()
                    } else {
                        device_name.trim().to_owned()
                    },
                    os: self.client_os.clone(),
                    role: "controller".to_owned(),
                    relay_url: local_addr
                        .relay_url
                        .clone()
                        .or_else(|| stored.relay_url.clone()),
                    direct_addrs: local_addr.direct_addrs.clone(),
                },
            )
            .await?;
        if !self.generation_is_current(generation) {
            return Ok(());
        }

        let env = client
            .list_host_devices(&stored.server_url, &stored.token)
            .await?;

        let mut synced_hosts = Vec::new();
        for dto in env.devices {
            if self.should_exclude_from_host_list(&dto) {
                continue;
            }
            if let Ok(ep) = EndpointIdentity::parse(&dto.endpoint_id) {
                synced_hosts.push((ep, dto));
            }
        }

        // 只读同步：账号主机列表只进内存，不写本地设备库。手机不被控、
        // 不注册主机，落库只会和旧记录撞 custom_alias 唯一约束。
        // 本地库只保留手动保存的「其他设备」。
        let memory_devices: Vec<Device> = synced_hosts
            .iter()
            .filter_map(|(ep, dto)| Self::memory_device(ep, dto))
            .collect();
        let legacy_mode = outcome == ControllerRegisterOutcome::LegacyServerFallback;
        let now_secs = Utc::now().timestamp();

        // 代次校验与写回、落盘同临界区：与登录/退出落盘串行，旧凭据不复活。
        let _persist = self.persist_lock.lock().await;
        let updated_to_persist = {
            let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            apply_sync_result(
                &mut guard,
                generation,
                legacy_mode,
                synced_hosts,
                memory_devices,
                stored.relay_url.as_deref(),
                now_secs,
            )
        };
        if let Some(updated) = updated_to_persist
            && let Ok(encoded) = serde_json::to_vec(&updated)
            && let Err(_) = self
                .vault
                .store_secret(MOBILE_ACCOUNT_VAULT_KEY, &encoded)
                .await
        {}
        Ok(())
    }

    fn generation_is_current(&self, generation: u64) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .state_generation
            == generation
    }

    /// 将本次发现的中继端口随账号写入 Vault，供离线启动时使用。
    pub(super) async fn finish_authenticate_and_persist(
        &self,
        clean_url: &str,
        auth: ServerAuthDto,
    ) -> Result<(), MobileError> {
        let client = self.client_for_current_certs();
        if let Ok((health, _)) = client.health(clean_url).await {
            self.record_health_metadata(&health);
        }
        let stored = {
            let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            let record = StoredMobileAccount {
                server_url: clean_url.to_owned(),
                username: auth.user.username,
                token: auth.token,
                relay_url: guard.discovered_relay_url.clone(),
                relay_quic_port: guard.discovered_quic_port,
                relay_stun_ports: guard.discovered_stun_ports,
                relay_quic_cert_pem: guard.discovered_cert_pem.clone(),
                legacy_server_mode: false,
                synced_host_count: 0,
                last_synced_unix_secs: None,
                trusted_host_endpoints: Vec::new(),
            };
            guard.legacy_server_mode = false;
            guard.synced_host_count = 0;
            guard.last_synced_unix_secs = None;
            guard.peer_hints.clear();
            guard.trusted_host_endpoints.clear();
            guard.synced_devices.clear();
            guard.session = Some(record.clone());
            guard.state_generation = guard.state_generation.wrapping_add(1);
            record
        };
        let encoded = serde_json::to_vec(&stored)
            .map_err(|err| MobileError::storage(format!("序列化账号凭据失败：{err}")))?;
        let _persist = self.persist_lock.lock().await;
        self.vault
            .store_secret(MOBILE_ACCOUNT_VAULT_KEY, &encoded)
            .await?;
        Ok(())
    }

    /// 清空本地内存账号状态与加密 Vault 凭据，并同步归零旧版服务端降级标记及发现的自建中继/QAD 证书元数据。
    /// 同时清除 STUN 端口，避免下个账号沿用上个账号的探测地址。
    pub(super) async fn clear_local_session(&self) -> Result<(), MobileError> {
        {
            let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            guard.session = None;
            guard.discovered_relay_url = None;
            guard.discovered_quic_port = None;
            guard.discovered_stun_ports = None;
            guard.discovered_cert_pem = None;
            guard.synced_host_count = 0;
            guard.last_synced_unix_secs = None;
            guard.legacy_server_mode = false;
            guard.peer_hints.clear();
            guard.trusted_host_endpoints.clear();
            guard.synced_devices.clear();
            guard.state_generation = guard.state_generation.wrapping_add(1);
        }
        let _persist = self.persist_lock.lock().await;
        self.vault.delete_secret(MOBILE_ACCOUNT_VAULT_KEY).await?;
        Ok(())
    }

    fn should_exclude_from_host_list(&self, dto: &ServerDeviceDto) -> bool {
        if dto
            .endpoint_id
            .eq_ignore_ascii_case(self.local_endpoint.as_str())
        {
            return true;
        }
        if matches!(
            dto.role.as_deref().map(str::to_ascii_lowercase).as_deref(),
            Some("controller")
        ) {
            return true;
        }
        matches!(
            dto.os.trim().to_ascii_lowercase().as_str(),
            "android" | "ios"
        )
    }

    /// 服务端 DTO 转内存设备视图（确定性 ID，同一 endpoint 每次同步一致）。
    fn memory_device(ep: &EndpointIdentity, dto: &ServerDeviceDto) -> Option<Device> {
        let now = Utc::now();
        let os = match dto.os.trim().to_ascii_lowercase().as_str() {
            "windows" => DeviceOs::Windows,
            "macos" | "mac" => DeviceOs::MacOs,
            "linux" => DeviceOs::Linux,
            _ => DeviceOs::Unknown,
        };
        let name = if dto.name.trim().is_empty() {
            "未命名设备".to_owned()
        } else {
            dto.name.clone()
        };
        let mut device = Device::new(name, ep.clone(), os, now).ok()?;
        // 确定性 ID：endpoint 哈希前 16 字节，避免每次同步 UI 选中态丢失。
        let mut bytes = [0u8; 16];
        for (i, b) in ep.as_str().bytes().enumerate() {
            bytes[i % 16] = bytes[i % 16].wrapping_mul(31).wrapping_add(b);
        }
        device.id = nndesk_domain::DeviceId(uuid::Uuid::from_bytes(bytes));
        device.favorite = dto.favorite;
        device.discovery_source = DeviceDiscoverySource::Saved;
        device.status = if dto.online {
            DeviceStatus::Online
        } else {
            DeviceStatus::Offline
        };
        device.lan_addresses = dto.direct_addrs.clone();
        if dto.online {
            device.last_seen_at = Some(now);
        }
        device.custom_alias = dto
            .alias
            .as_deref()
            .map(str::trim)
            .filter(|alias| !alias.is_empty())
            .map(str::to_owned);
        Some(device)
    }

    /// 直接覆盖可选端口，使旧服务器或撤销的 STUN 通告能清空旧值。
    fn record_health_metadata(&self, health: &ServerHealthDto) {
        let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        guard.discovered_relay_url = health.relay_url.clone();
        guard.discovered_quic_port = health.relay_quic_port;
        guard.discovered_stun_ports = health.relay_stun_ports;
        guard.discovered_cert_pem = health.relay_quic_cert_pem.clone();
    }

    /// 更新健康探测结果，只将同一自建服的 QAD 证书和 QAD/STUN 端口变更写回加密 Vault。
    pub(super) async fn record_health_metadata_and_persist(
        &self,
        health: &ServerHealthDto,
        expected_server_url: Option<&str>,
    ) {
        let generation = self
            .state
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .state_generation;
        let _persist = self.persist_lock.lock().await;
        let updated_to_persist = {
            let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            if guard.state_generation != generation {
                return;
            }
            guard.discovered_relay_url = health.relay_url.clone();
            guard.discovered_quic_port = health.relay_quic_port;
            guard.discovered_stun_ports = health.relay_stun_ports;
            guard.discovered_cert_pem = health.relay_quic_cert_pem.clone();

            if let Some(sess) = guard.session.as_mut()
                && expected_server_url.is_none_or(|url| url.eq_ignore_ascii_case(&sess.server_url))
                && (sess.relay_url != health.relay_url
                    || sess.relay_quic_port != health.relay_quic_port
                    || sess.relay_stun_ports != health.relay_stun_ports
                    || sess.relay_quic_cert_pem != health.relay_quic_cert_pem)
            {
                sess.relay_url = health.relay_url.clone();
                sess.relay_quic_port = health.relay_quic_port;
                sess.relay_stun_ports = health.relay_stun_ports;
                sess.relay_quic_cert_pem = health.relay_quic_cert_pem.clone();
                Some(sess.clone())
            } else {
                None
            }
        };

        if let Some(updated) = updated_to_persist
            && let Ok(encoded) = serde_json::to_vec(&updated)
            && let Err(_) = self
                .vault
                .store_secret(MOBILE_ACCOUNT_VAULT_KEY, &encoded)
                .await
        {}
    }

    pub(super) fn client_for_current_certs(&self) -> MobileServerClient {
        let extra_der = {
            let guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            let pem = guard.discovered_cert_pem.as_deref().or_else(|| {
                guard
                    .session
                    .as_ref()
                    .and_then(|s| s.relay_quic_cert_pem.as_deref())
            });
            parse_pem_certs_to_der(pem)
        };
        let client = MobileServerClient::new(&extra_der).unwrap_or_else(|_| self.api.clone());
        // 新建客户端默认无密钥，必须继承已保存的访问密钥，否则登录/同步不带 X-Access-Key。
        client.set_access_key(self.api.access_key());
        client
    }

    /// 按自定义 ID 经服务端免登录 resolve 解析目标寻址（带访问密钥头）。
    /// `fallback_server_url` 为未登录时设置里的自建服务器/中继地址；都缺时用默认服务器。
    pub(crate) async fn resolve_alias_peer(
        &self,
        alias: &str,
        fallback_server_url: Option<&str>,
    ) -> Result<PeerAddress, MobileError> {
        if self.api.access_key().is_none() {
            // 与同步统一门控：未填访问密钥不发 resolve，避免空密钥被服务端拒刷屏。
            return Err(MobileError::AuthFailed {
                reason: "未配置访问密钥，已跳过自定义 ID 解析（填好密钥后重试）".to_owned(),
            });
        }
        let server_url = {
            let guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            guard
                .session
                .as_ref()
                .map(|s| s.server_url.clone())
                .filter(|u| !u.trim().is_empty())
        }
        .or_else(|| {
            fallback_server_url
                .map(str::trim)
                .filter(|u| !u.is_empty())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "http://zeliu.goip.de:21116".to_owned());
        let dto = self
            .client_for_current_certs()
            .resolve_alias(&server_url, alias)
            .await?;
        Ok(PeerAddress {
            endpoint_id: EndpointIdentity::parse(&dto.endpoint_id)?,
            direct_addrs: dto.direct_addrs,
            relay_url: dto.relay_url,
        })
    }
}

/// 代次匹配才把同步结果写回内存态并返回待落盘会话；代次已变（换账号/退出/清密钥）
/// 整批丢弃返回 `None`，旧账号主机不进新会话、旧凭据不落盘。
fn apply_sync_result(
    state: &mut AccountMemoryState,
    generation: u64,
    legacy_mode: bool,
    synced_hosts: Vec<(EndpointIdentity, ServerDeviceDto)>,
    memory_devices: Vec<Device>,
    fallback_relay_url: Option<&str>,
    now_secs: i64,
) -> Option<StoredMobileAccount> {
    if state.state_generation != generation || state.session.is_none() {
        return None;
    }
    let synced_count = synced_hosts.len();
    state.legacy_server_mode = legacy_mode;
    state.synced_host_count = synced_count;
    state.last_synced_unix_secs = Some(now_secs);
    state.peer_hints.clear();
    state.trusted_host_endpoints.clear();
    state.synced_devices = memory_devices;
    let mut persisted_trusted = Vec::new();
    for (ep, dto) in synced_hosts {
        let ep_str = ep.as_str().to_owned();
        if !legacy_mode {
            state.trusted_host_endpoints.insert(ep_str.clone());
            persisted_trusted.push(ep_str.clone());
        }
        state.peer_hints.insert(
            ep_str,
            PeerAddress {
                endpoint_id: ep,
                direct_addrs: dto.direct_addrs,
                relay_url: dto
                    .relay_url
                    .or_else(|| fallback_relay_url.map(str::to_owned)),
            },
        );
    }
    let sess = state.session.as_mut()?;
    sess.legacy_server_mode = legacy_mode;
    sess.synced_host_count = synced_count;
    sess.last_synced_unix_secs = Some(now_secs);
    sess.trusted_host_endpoints = persisted_trusted;
    Some(sess.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_with_session(generation: u64) -> AccountMemoryState {
        AccountMemoryState {
            session: Some(StoredMobileAccount {
                server_url: "http://example.invalid:21116".to_owned(),
                username: "new-account".to_owned(),
                token: "token".to_owned(),
                relay_url: None,
                relay_quic_port: None,
                relay_stun_ports: None,
                relay_quic_cert_pem: None,
                legacy_server_mode: false,
                synced_host_count: 0,
                last_synced_unix_secs: None,
                trusted_host_endpoints: Vec::new(),
            }),
            state_generation: generation,
            ..Default::default()
        }
    }

    #[test]
    fn stale_generation_sync_result_is_discarded() {
        // 旧账号同步在途时已换新账号（代次递增）：结果不写回、不落盘。
        let mut state = state_with_session(2);
        let applied = apply_sync_result(&mut state, 1, false, Vec::new(), Vec::new(), None, 42);
        assert!(applied.is_none());
        assert_eq!(state.synced_host_count, 0);
        assert_eq!(state.last_synced_unix_secs, None);
    }

    #[test]
    fn current_generation_sync_result_applies() {
        let mut state = state_with_session(3);
        let applied = apply_sync_result(&mut state, 3, false, Vec::new(), Vec::new(), None, 42);
        assert!(applied.is_some());
        assert_eq!(state.last_synced_unix_secs, Some(42));
    }

    #[test]
    fn logged_out_state_discards_sync_result() {
        let mut state = state_with_session(1);
        state.session = None;
        assert!(
            apply_sync_result(&mut state, 1, false, Vec::new(), Vec::new(), None, 42).is_none()
        );
    }
}
