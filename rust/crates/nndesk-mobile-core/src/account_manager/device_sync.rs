//! `MobileAccountManager` 账号机器只读同步与回写（新协议，旧协议不兼容）：
//! - 同步 = `POST /api/v1/trust/report`（上报本机 endpoint 供同账号免密）
//!   + `GET /api/v1/machines`（只读拉列表，手机不注册设备行、不写回）；
//! - 全部机器都显示，不按 role/os 过滤；单台 DTO 异常只跳过该台；
//! - 同步卡改名/收藏走 `PATCH /api/v1/machines/{fingerprint}`、删除走
//!   `DELETE /api/v1/machines/{fingerprint}` 真删，失败如实上抛不假报；
//! - 空访问密钥不发请求；同步单飞 + 代次校验，换账号不串；
//!   同步失败记入状态摘要透出界面，不吞。
//!
//! @author kongweiguang

use chrono::{DateTime, TimeZone, Utc};
use nndesk_application::ports::{storage::SecretVault, transport::PeerAddress};
use nndesk_domain::{
    Device, DeviceDiscoverySource, DeviceOs, DeviceStatus, EndpointIdentity, MacAddress,
    WakeOnLanConfig,
};

use super::{
    AccountMemoryState, MOBILE_ACCOUNT_VAULT_KEY, MobileAccountManager, StoredMobileAccount,
};
use crate::{
    error::MobileError,
    server_client::{
        MachinePatch, MobileServerClient, ServerAuthDto, ServerHealthDto, ServerMachineDto,
        parse_pem_certs_to_der,
    },
};

impl MobileAccountManager {
    /// 同步账号机器列表：先上报信任，再只读拉列表进内存（不落本地设备库）。
    /// 单飞串行 + 代次校验：同步途中换账号/退出/清密钥，旧结果整批丢弃，不进新会话。
    /// 失败记入 `last_sync_error` 供界面摘要透出，并原样上抛调用方报错。
    pub async fn sync_devices_internal(&self) -> Result<(), MobileError> {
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
        let result = self.sync_once(&stored, generation).await;
        if let Err(err) = &result {
            let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            if guard.state_generation == generation && guard.session.is_some() {
                guard.last_sync_error = Some(err.to_string());
            }
        }
        result
    }

    async fn sync_once(
        &self,
        stored: &StoredMobileAccount,
        generation: u64,
    ) -> Result<(), MobileError> {
        let client = self.client_for_current_certs();
        if client.access_key().is_none() {
            // 未填访问密钥：不发任何请求，避免空密钥被服务端拒刷屏；填好保存后自动同步。
            return Err(MobileError::AuthFailed {
                reason: "未配置访问密钥，已跳过设备同步（填好密钥后自动同步）".to_owned(),
            });
        }
        client
            .report_trust(
                &stored.server_url,
                &stored.token,
                self.local_endpoint.as_str(),
            )
            .await?;
        if !self.generation_is_current(generation) {
            return Ok(());
        }
        let env = client
            .list_machines(&stored.server_url, &stored.token)
            .await?;

        let (synced, logged_out) = partition_machines(env.machines);
        let now_secs = Utc::now().timestamp();

        // 代次校验与写回、落盘同临界区：与登录/退出落盘串行，旧凭据不复活。
        let _persist = self.persist_lock.lock().await;
        let updated_to_persist = {
            let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            apply_sync_result(
                &mut guard,
                generation,
                synced,
                logged_out,
                &env.trusted_endpoint_ids,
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

    /// 同步卡改名/收藏/WoL 回写服务端（PATCH 按指纹），成功才更新内存卡片；
    /// 失败原样上抛，界面不假报。返回更新后的卡片设备。
    pub async fn patch_synced_machine(
        &self,
        device_id: &str,
        patch: MachinePatch,
    ) -> Result<Device, MobileError> {
        let (stored, generation, mut device, fingerprint) =
            self.synced_machine_context(device_id)?;
        let client = self.client_for_current_certs();
        if client.access_key().is_none() {
            return Err(MobileError::AuthFailed {
                reason: "未配置访问密钥，已跳过机器回写（填好密钥后重试）".to_owned(),
            });
        }
        client
            .patch_machine(&stored.server_url, &stored.token, &fingerprint, &patch)
            .await?;
        if let Some(name) = &patch.name {
            device.name = name.clone();
        }
        if let Some(favorite) = patch.favorite {
            device.favorite = favorite;
        }
        apply_wol_patch(&mut device, &patch);
        device.updated_at = Utc::now();
        // 代次已变（换账号）时不把旧账号卡片写进新会话内存；服务端回写已生效如实返回。
        if self.generation_is_current(generation) {
            let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(slot) = guard
                .synced_devices
                .iter_mut()
                .find(|d| d.id.to_string() == device_id)
            {
                *slot = device.clone();
            }
        }
        Ok(device)
    }

    /// 同步卡真删服务端机器（DELETE 按指纹），成功才从内存列表移除；
    /// 失败原样上抛。卡片已不在同步列表时返回 `false`，不假报。
    pub async fn delete_synced_machine(&self, device_id: &str) -> Result<bool, MobileError> {
        let (stored, generation, device, fingerprint) =
            match self.synced_machine_context(device_id) {
                Ok(ctx) => ctx,
                Err(MobileError::NotFound { .. }) => return Ok(false),
                Err(err) => return Err(err),
            };
        let client = self.client_for_current_certs();
        if client.access_key().is_none() {
            return Err(MobileError::AuthFailed {
                reason: "未配置访问密钥，已跳过机器删除（填好密钥后重试）".to_owned(),
            });
        }
        client
            .delete_machine(&stored.server_url, &stored.token, &fingerprint)
            .await?;
        if self.generation_is_current(generation) {
            let _persist = self.persist_lock.lock().await;
            let updated_to_persist = {
                let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
                if guard.state_generation != generation {
                    None
                } else {
                    guard
                        .synced_devices
                        .retain(|d| d.id.to_string() != device_id);
                    guard.peer_hints.remove(device.endpoint_id.as_str());
                    guard
                        .trusted_host_endpoints
                        .remove(device.endpoint_id.as_str());
                    let persisted_trusted: Vec<String> =
                        guard.trusted_host_endpoints.iter().cloned().collect();
                    guard.session.as_mut().map(|sess| {
                        sess.trusted_host_endpoints = persisted_trusted;
                        sess.clone()
                    })
                }
            };
            if let Some(updated) = updated_to_persist
                && let Ok(encoded) = serde_json::to_vec(&updated)
            {
                let _ = self
                    .vault
                    .store_secret(MOBILE_ACCOUNT_VAULT_KEY, &encoded)
                    .await;
            }
        }
        Ok(true)
    }

    fn synced_machine_context(
        &self,
        device_id: &str,
    ) -> Result<(StoredMobileAccount, u64, Device, String), MobileError> {
        let guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let session = guard
            .session
            .clone()
            .ok_or_else(|| MobileError::AuthFailed {
                reason: "尚未登录自建服务器账号".to_owned(),
            })?;
        let device = guard
            .synced_devices
            .iter()
            .find(|d| d.id.to_string() == device_id)
            .cloned()
            .ok_or_else(|| MobileError::NotFound {
                reason: "同步机器不存在或已移除".to_owned(),
            })?;
        let fingerprint = guard
            .synced_fingerprints
            .get(device_id)
            .cloned()
            .ok_or_else(|| MobileError::NotFound {
                reason: "同步机器缺少指纹，无法回写".to_owned(),
            })?;
        Ok((session, guard.state_generation, device, fingerprint))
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
                last_synced_unix_secs: None,
                trusted_host_endpoints: Vec::new(),
            };
            guard.last_synced_unix_secs = None;
            guard.last_sync_error = None;
            guard.peer_hints.clear();
            guard.trusted_host_endpoints.clear();
            guard.synced_devices.clear();
            guard.logged_out_devices.clear();
            guard.synced_fingerprints.clear();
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

    /// 清空本地内存账号状态与加密 Vault 凭据，并同步归零发现的自建中继/QAD 证书元数据。
    /// 同时清除 STUN 端口，避免下个账号沿用上个账号的探测地址。
    pub(super) async fn clear_local_session(&self) -> Result<(), MobileError> {
        {
            let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            guard.session = None;
            guard.discovered_relay_url = None;
            guard.discovered_quic_port = None;
            guard.discovered_stun_ports = None;
            guard.discovered_cert_pem = None;
            guard.last_synced_unix_secs = None;
            guard.last_sync_error = None;
            guard.peer_hints.clear();
            guard.trusted_host_endpoints.clear();
            guard.synced_devices.clear();
            guard.logged_out_devices.clear();
            guard.synced_fingerprints.clear();
            guard.state_generation = guard.state_generation.wrapping_add(1);
        }
        let _persist = self.persist_lock.lock().await;
        self.vault.delete_secret(MOBILE_ACCOUNT_VAULT_KEY).await?;
        Ok(())
    }

    /// 服务端机器 DTO 转内存设备视图（确定性 ID 按指纹，endpoint 变更时卡片身份不变）。
    pub(super) fn memory_device(ep: &EndpointIdentity, dto: &ServerMachineDto) -> Option<Device> {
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
            dto.name.trim().to_owned()
        };
        let mut device = Device::new(name, ep.clone(), os, now).ok()?;
        let mut bytes = [0u8; 16];
        for (i, b) in dto.fingerprint.trim().bytes().enumerate() {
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
        device.latency_ms = if dto.online { dto.latency_ms } else { None };
        device.last_seen_at =
            parse_last_seen_at(dto.last_seen_at.as_deref()).or_else(|| dto.online.then_some(now));
        device.custom_alias = dto
            .alias
            .as_deref()
            .map(str::trim)
            .filter(|alias| !alias.is_empty())
            .map(str::to_owned);
        device.wol = wol_config(dto.wol_mac.as_deref(), dto.wol_broadcast.as_deref());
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

    /// 按自定义 ID 经服务端免登录 resolve 解析目标寻址（带访问密钥头）：
    /// 返回 endpoint + direct_addrs + relay_url，连接直连优先、中继兜底。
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

fn wol_config(mac: Option<&str>, broadcast: Option<&str>) -> Option<WakeOnLanConfig> {
    let mac = MacAddress::parse(mac?).ok()?;
    let mut config = WakeOnLanConfig::new(mac);
    if let Some(addr) = broadcast.map(str::trim).filter(|a| !a.is_empty()) {
        config.broadcast_addr = addr.to_owned();
    }
    Some(config)
}

fn apply_wol_patch(device: &mut Device, patch: &MachinePatch) {
    if patch.wol_mac.is_none() && patch.wol_broadcast.is_none() {
        return;
    }
    let current_mac = device.wol.as_ref().map(|wol| wol.mac_address.to_string());
    let current_broadcast = device.wol.as_ref().map(|wol| wol.broadcast_addr.clone());
    device.wol = wol_config(
        patch.wol_mac.as_deref().or(current_mac.as_deref()),
        patch
            .wol_broadcast
            .as_deref()
            .or(current_broadcast.as_deref()),
    );
}

/// `last_seen_at` 兼容 RFC3339 与 Unix 秒（数字已在 DTO 层归一为字符串）。
fn parse_last_seen_at(raw: Option<&str>) -> Option<DateTime<Utc>> {
    let raw = raw.map(str::trim).filter(|s| !s.is_empty())?;
    if let Ok(parsed) = DateTime::parse_from_rfc3339(raw) {
        return Some(parsed.with_timezone(&Utc));
    }
    raw.parse::<i64>()
        .ok()
        .and_then(|secs| Utc.timestamp_opt(secs, 0).single())
}

type MachineEntry = (EndpointIdentity, ServerMachineDto, Device);

/// 按 `logged_in` 分区：已登录进「我的设备」；已退出且设了自定义 ID 的进
/// 「其他设备」（内存条目，连接走 ID resolve + 密码）；已退出无 ID 直接不显示。
/// 不按 role/os 过滤；指纹/endpoint 异常的单台跳过，同指纹重复行只留首台；
/// 同 endpoint 已有已登录机器时丢弃已退出条目，重新登录不留重复卡。
fn partition_machines(machines: Vec<ServerMachineDto>) -> (Vec<MachineEntry>, Vec<MachineEntry>) {
    let mut seen_fingerprints = std::collections::HashSet::new();
    let mut synced: Vec<MachineEntry> = Vec::new();
    let mut logged_out: Vec<MachineEntry> = Vec::new();
    for dto in machines {
        let fingerprint = dto.fingerprint.trim().to_owned();
        if fingerprint.is_empty() || !seen_fingerprints.insert(fingerprint) {
            continue;
        }
        let has_alias = dto
            .alias
            .as_deref()
            .is_some_and(|alias| !alias.trim().is_empty());
        if !dto.logged_in && !has_alias {
            continue;
        }
        let Ok(ep) = EndpointIdentity::parse(&dto.endpoint_id) else {
            continue;
        };
        let Some(device) = MobileAccountManager::memory_device(&ep, &dto) else {
            continue;
        };
        if dto.logged_in {
            synced.push((ep, dto, device));
        } else {
            logged_out.push((ep, dto, device));
        }
    }
    let synced_eps: std::collections::HashSet<&str> =
        synced.iter().map(|(ep, _, _)| ep.as_str()).collect();
    logged_out.retain(|(ep, _, _)| !synced_eps.contains(ep.as_str()));
    (synced, logged_out)
}

/// 代次匹配才把同步结果写回内存态并返回待落盘会话；代次已变（换账号/退出/清密钥）
/// 整批丢弃返回 `None`，旧账号机器不进新会话、旧凭据不落盘。
/// 信任集合 = 服务端 `trusted_endpoint_ids` ∪ 已登录机器 endpoint（同账号免密）；
/// 已退出机器只留寻址提示、绝不进信任集合（服务端信任表残留也强制剔除），连接必须输密码。
#[allow(clippy::too_many_arguments)]
fn apply_sync_result(
    state: &mut AccountMemoryState,
    generation: u64,
    synced: Vec<MachineEntry>,
    logged_out: Vec<MachineEntry>,
    trusted_endpoint_ids: &[String],
    fallback_relay_url: Option<&str>,
    now_secs: i64,
) -> Option<StoredMobileAccount> {
    if state.state_generation != generation || state.session.is_none() {
        return None;
    }
    state.last_synced_unix_secs = Some(now_secs);
    state.last_sync_error = None;
    state.peer_hints.clear();
    state.trusted_host_endpoints.clear();
    for ep in trusted_endpoint_ids {
        if let Ok(parsed) = EndpointIdentity::parse(ep) {
            state
                .trusted_host_endpoints
                .insert(parsed.as_str().to_owned());
        }
    }
    state.synced_devices = synced.iter().map(|(_, _, device)| device.clone()).collect();
    state.logged_out_devices = logged_out
        .iter()
        .map(|(_, _, device)| device.clone())
        .collect();
    state.synced_fingerprints = synced
        .iter()
        .map(|(_, dto, device)| (device.id.to_string(), dto.fingerprint.trim().to_owned()))
        .collect();
    for (ep, dto, _) in synced {
        let ep_str = ep.as_str().to_owned();
        state.trusted_host_endpoints.insert(ep_str.clone());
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
    for (ep, dto, _) in logged_out {
        let ep_str = ep.as_str().to_owned();
        state.trusted_host_endpoints.remove(&ep_str);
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
    let persisted_trusted: Vec<String> = state.trusted_host_endpoints.iter().cloned().collect();
    let sess = state.session.as_mut()?;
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
        let applied = apply_sync_result(&mut state, 1, Vec::new(), Vec::new(), &[], None, 42);
        assert!(applied.is_none());
        assert!(state.synced_devices.is_empty());
        assert_eq!(state.last_synced_unix_secs, None);
    }

    #[test]
    fn current_generation_sync_result_applies_and_clears_error() {
        let mut state = state_with_session(3);
        state.last_sync_error = Some("旧失败".to_owned());
        let applied = apply_sync_result(&mut state, 3, Vec::new(), Vec::new(), &[], None, 42);
        assert!(applied.is_some());
        assert_eq!(state.last_synced_unix_secs, Some(42));
        assert_eq!(state.last_sync_error, None);
    }

    #[test]
    fn logged_out_state_discards_sync_result() {
        let mut state = state_with_session(1);
        state.session = None;
        assert!(apply_sync_result(&mut state, 1, Vec::new(), Vec::new(), &[], None, 42).is_none());
    }

    fn dto(fp: &str, ep: &str, alias: Option<&str>, logged_in: bool) -> ServerMachineDto {
        ServerMachineDto {
            fingerprint: fp.to_owned(),
            endpoint_id: ep.to_owned(),
            name: fp.to_owned(),
            os: "windows".to_owned(),
            alias: alias.map(str::to_owned),
            online: true,
            logged_in,
            ..Default::default()
        }
    }

    #[test]
    fn partition_logged_in_mine_logged_out_with_alias_other_without_alias_hidden() {
        let (synced, logged_out) = partition_machines(vec![
            dto("fp-mine", "endpoint-mine", Some("111"), true),
            dto("fp-out", "endpoint-out", Some("222"), false),
            dto("fp-noid", "endpoint-noid", None, false),
            dto("fp-blank", "endpoint-blank", Some("  "), false),
        ]);
        assert_eq!(synced.len(), 1);
        assert_eq!(synced[0].2.custom_alias.as_deref(), Some("111"));
        assert_eq!(logged_out.len(), 1);
        assert_eq!(logged_out[0].2.custom_alias.as_deref(), Some("222"));
        assert_eq!(logged_out[0].2.status, DeviceStatus::Online);
    }

    #[test]
    fn partition_relogin_returns_to_mine_without_duplicate() {
        // 退出时在其他设备；重新登录后只在我的设备，其他设备不留重复。
        let (_, out) = partition_machines(vec![dto("fp-a", "endpoint-a", Some("666"), false)]);
        assert_eq!(out.len(), 1);
        let (synced, out) = partition_machines(vec![dto("fp-a", "endpoint-a", Some("666"), true)]);
        assert_eq!(synced.len(), 1);
        assert!(out.is_empty());
        // 同 endpoint 双行（一已登录一已退出）只留已登录卡。
        let (synced, out) = partition_machines(vec![
            dto("fp-old", "endpoint-a", Some("666"), false),
            dto("fp-new", "endpoint-a", Some("666"), true),
        ]);
        assert_eq!(synced.len(), 1);
        assert!(out.is_empty());
    }

    #[test]
    fn apply_sync_logged_out_not_trusted_even_if_server_trusts_it() {
        let (synced, logged_out) = partition_machines(vec![
            dto("fp-mine", "endpoint-mine", Some("111"), true),
            dto("fp-out", "endpoint-out", Some("222"), false),
        ]);
        let mut state = state_with_session(1);
        // 服务端信任表残留已退出机器 endpoint，也必须剔除（不免密）。
        let trusted = vec!["endpoint-out".to_owned()];
        assert!(apply_sync_result(&mut state, 1, synced, logged_out, &trusted, None, 42).is_some());
        assert_eq!(state.synced_devices.len(), 1);
        assert_eq!(state.logged_out_devices.len(), 1);
        assert!(state.trusted_host_endpoints.contains("endpoint-mine"));
        assert!(!state.trusted_host_endpoints.contains("endpoint-out"));
        // 寻址提示保留（连接走 ID resolve 时也有直连/中继兜底），指纹表不含已退出机器。
        assert!(state.peer_hints.contains_key("endpoint-out"));
        assert_eq!(state.synced_fingerprints.len(), 1);
    }

    #[test]
    fn last_seen_at_parses_rfc3339_and_unix_secs() {
        assert_eq!(
            parse_last_seen_at(Some("2026-12-23T00:00:00Z")).map(|ts| ts.timestamp()),
            Some(1_797_984_000)
        );
        assert_eq!(
            parse_last_seen_at(Some("1797984000")).map(|ts| ts.timestamp()),
            Some(1_797_984_000)
        );
        assert_eq!(parse_last_seen_at(Some("garbage")), None);
        assert_eq!(parse_last_seen_at(None), None);
    }
}
