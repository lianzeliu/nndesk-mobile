//! `MobileAccountManager` 受控主机同步、过滤入库与加密 Vault 凭据持久化辅助实现（从 `account_manager.rs` 拆出以保持单文件 <= 490 行）。
//!
//! @author kongweiguang

use chrono::Utc;
use nndesk_application::ports::{
    storage::{DeviceRepository, SecretVault},
    transport::PeerAddress,
};
use nndesk_domain::{
    Device, DeviceDiscoverySource, DeviceOs, DeviceStatus, EndpointIdentity, MacAddress,
    WakeOnLanConfig,
};

use super::{MOBILE_ACCOUNT_VAULT_KEY, MobileAccountManager, StoredMobileAccount};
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
    pub async fn sync_devices_internal(
        &self,
        device_name: &str,
        local_addr: &PeerAddress,
    ) -> Result<(), MobileError> {
        let stored = {
            let guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            guard
                .session
                .clone()
                .ok_or_else(|| MobileError::AuthFailed {
                    reason: "尚未登录自建服务器账号".to_owned(),
                })?
        };
        let client = self.client_for_current_certs();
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

        for (ep, dto) in &synced_hosts {
            self.upsert_synced_host_device(ep, dto).await?;
        }

        let legacy_mode = outcome == ControllerRegisterOutcome::LegacyServerFallback;
        if legacy_mode {
            self.diagnostics.record(
                "account",
                "自建服务端拒绝移动端 controller 注册，已降级为兼容旧服只读列表模式（请升级 nndesk-server 至 v0.1.1+ 开启同账号免密直连）",
            );
        }

        let now_secs = Utc::now().timestamp();
        let synced_count = synced_hosts.len();
        let updated_to_persist = {
            let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
            guard.legacy_server_mode = legacy_mode;
            guard.synced_host_count = synced_count;
            guard.last_synced_unix_secs = Some(now_secs);
            guard.peer_hints.clear();
            guard.trusted_host_endpoints.clear();
            let mut persisted_trusted = Vec::new();
            for (ep, dto) in synced_hosts {
                let ep_str = ep.as_str().to_owned();
                if !legacy_mode {
                    guard.trusted_host_endpoints.insert(ep_str.clone());
                    persisted_trusted.push(ep_str.clone());
                }
                guard.peer_hints.insert(
                    ep_str,
                    PeerAddress {
                        endpoint_id: ep,
                        direct_addrs: dto.direct_addrs,
                        relay_url: dto.relay_url.or_else(|| stored.relay_url.clone()),
                    },
                );
            }
            if let Some(sess) = guard.session.as_mut() {
                sess.legacy_server_mode = legacy_mode;
                sess.synced_host_count = synced_count;
                sess.last_synced_unix_secs = Some(now_secs);
                sess.trusted_host_endpoints = persisted_trusted;
                Some(sess.clone())
            } else {
                None
            }
        };

        if let Some(updated) = updated_to_persist
            && let Ok(encoded) = serde_json::to_vec(&updated)
            && let Err(err) = self
                .vault
                .store_secret(MOBILE_ACCOUNT_VAULT_KEY, &encoded)
                .await
        {
            self.diagnostics.record(
                "account",
                format!("持久化账号同步与免密信任快照失败：{err}"),
            );
        }
        Ok(())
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
            guard.session = Some(record.clone());
            record
        };
        let encoded = serde_json::to_vec(&stored)
            .map_err(|err| MobileError::storage(format!("序列化账号凭据失败：{err}")))?;
        self.vault
            .store_secret(MOBILE_ACCOUNT_VAULT_KEY, &encoded)
            .await?;
        self.diagnostics.record(
            "account",
            format!("账号 {} 鉴权完成并已保存会话凭据", stored.username),
        );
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
        }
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

    async fn upsert_synced_host_device(
        &self,
        ep: &EndpointIdentity,
        dto: &ServerDeviceDto,
    ) -> Result<(), MobileError> {
        let now = Utc::now();
        let os = match dto.os.trim().to_ascii_lowercase().as_str() {
            "windows" => DeviceOs::Windows,
            "macos" | "mac" => DeviceOs::MacOs,
            "linux" => DeviceOs::Linux,
            _ => DeviceOs::Unknown,
        };
        let mut device = match self.device_repo.find_by_endpoint(ep).await? {
            Some(existing) => existing,
            None => Device::new(dto.name.clone(), ep.clone(), os, now)?,
        };
        if !dto.name.trim().is_empty() {
            let _ = device.rename(dto.name.clone(), now);
        }
        device.os = os;
        device.favorite = dto.favorite || device.favorite;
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
        if let Some(raw_mac) = dto.wol_mac.as_deref()
            && let Ok(mac) = MacAddress::parse(raw_mac)
        {
            let mut wol = WakeOnLanConfig::new(mac);
            if let Some(bcast) = dto
                .wol_broadcast
                .as_deref()
                .filter(|s| !s.trim().is_empty())
            {
                wol.broadcast_addr = bcast.trim().to_owned();
            }
            let _ = device.set_wol(Some(wol), now);
        }
        // 同步服务端自定义 ID 到本地记录，设备卡片据此在电脑名下显示 ID。
        // 本函数只处理账号同步集内的设备，alias 以服务端为准：服务端为空
        // （ID 已被清除）时本地旧 ID 一并清掉，避免仍显示旧 ID。
        device.custom_alias = dto
            .alias
            .as_deref()
            .map(str::trim)
            .filter(|alias| !alias.is_empty())
            .map(str::to_owned);
        // 本地 custom_alias 有唯一索引：同一 ID 若还挂在别的本地记录上
        // （如「其他设备」旧条目），先清掉旧持有者，否则保存撞唯一约束、
        // 整次同步失败。服务端已确认该 ID 归本设备，旧记录显示应让位。
        if let Some(alias) = device.custom_alias.clone() {
            for mut other in self.device_repo.list_devices().await? {
                if other.endpoint_id != device.endpoint_id
                    && other
                        .custom_alias
                        .as_deref()
                        .is_some_and(|held| held.eq_ignore_ascii_case(&alias))
                {
                    other.custom_alias = None;
                    self.device_repo.save_device_details(&other).await?;
                }
            }
        }
        self.device_repo
            .save_cloud_synced_device_details(&device)
            .await?;
        Ok(())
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
        let updated_to_persist = {
            let mut guard = self.state.lock().unwrap_or_else(|p| p.into_inner());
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
            && let Err(err) = self
                .vault
                .store_secret(MOBILE_ACCOUNT_VAULT_KEY, &encoded)
                .await
        {
            self.diagnostics
                .record("account", format!("持久化刷新后的 QAD 证书提示失败：{err}"));
        }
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
