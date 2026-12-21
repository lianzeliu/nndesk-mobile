//! `MobileCoreRuntime` 内部异步实现与设备目录/账号同步辅助逻辑（地址解析与中继推导拆入 `helpers_addr.rs`）。
//!
//! @author kongweiguang

#[path = "helpers_addr.rs"]
mod helpers_addr;

pub(crate) use self::helpers_addr::parse_device_uuid;
pub use self::helpers_addr::{
    merge_and_prioritize_direct_addrs, resolve_effective_relay_policy_and_hint, urls_contain_relay,
};

use std::sync::Arc;

use nndesk_application::ports::storage::{DeviceRepository, SettingsStore};
use nndesk_domain::{Device, DeviceStatus, MacAddress, WakeOnLanConfig};

use crate::{
    error::MobileError,
    runtime::MobileCoreRuntime,
    session::MobileRemoteSession,
    types::{MobileAccountSnapshot, MobileDeviceItem, MobileSettings},
};

impl MobileCoreRuntime {
    /// 在内部多线程 Tokio Reactor 上派发异步任务。
    pub(crate) async fn spawn_on_tokio<F, T>(&self, fut: F) -> Result<T, MobileError>
    where
        F: std::future::Future<Output = Result<T, MobileError>> + Send + 'static,
        T: Send + 'static,
    {
        self.tokio_rt
            .spawn(fut)
            .await
            .map_err(|err| MobileError::internal(format!("异步任务异常中止：{err}")))?
    }

    /// 后台执行 Wi-Fi ↔ 5G 切网端点重绑与活跃远控会话平滑重连。
    pub(crate) fn handle_network_changed_bg(self: Arc<Self>) {
        self.diagnostics.record(
            "network",
            "收到宿主网络切换通知，启动端点重绑与会话平滑重连",
        );
        let rt_clone = Arc::clone(&self);
        self.tokio_rt.spawn(async move {
            rt_clone.lightweight_pool.clear_all().await;
            let (policy, hint) = rt_clone.effective_relay_policy_and_hint();
            if let Err(err) = rt_clone.transport_hub.force_rebind(policy, hint).await {
                rt_clone
                    .diagnostics
                    .record("network", format!("切网重绑端点异常：{err}"));
            }
            // 重绑后本机直连地址已变：已登录则立即同步一次，把新地址上报
            // 服务端并刷新主机列表，否则对端仍按旧地址找本机。
            if rt_clone.account.snapshot().signed_in {
                let dev_name = rt_clone.current_device_name();
                let local_addr = rt_clone.transport_hub.local_peer_address();
                if let Err(err) = rt_clone
                    .account
                    .sync_devices_internal(&dev_name, &local_addr)
                    .await
                {
                    rt_clone
                        .diagnostics
                        .record("network", format!("切网后账号同步异常：{err}"));
                }
            }
            for sess in rt_clone.live_sessions() {
                let _ = sess.trigger_network_reconnect().await;
            }
        });
    }

    /// 聚合本地 SQLite 设备簿与自建服缓存地址（同内网直连靠服务器同步的地址提示，无局域网发现）。
    pub(crate) async fn collect_merged_devices(
        &self,
    ) -> Result<Vec<MobileDeviceItem>, MobileError> {
        let local_ep = self.transport_hub.local_peer_address().endpoint_id;
        let saved = self.device_repo.list_devices().await?;
        let mut list: Vec<Device> = saved
            .into_iter()
            .filter(|dev| dev.endpoint_id != local_ep)
            .collect();
        list.sort_by(|a, b| {
            b.favorite
                .cmp(&a.favorite)
                .then_with(|| {
                    (b.status == DeviceStatus::Online).cmp(&(a.status == DeviceStatus::Online))
                })
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(list
            .iter()
            .map(|dev| {
                let (hint, trusted) = self.account.lookup_peer_context(dev.endpoint_id.as_str());
                MobileDeviceItem::from_domain(dev, hint.and_then(|h| h.relay_url), trusted)
            })
            .collect())
    }

    pub(crate) async fn rename_device_inner(
        &self,
        device_id: &str,
        new_name: String,
    ) -> Result<MobileDeviceItem, MobileError> {
        let id = parse_device_uuid(device_id)?;
        let updated = self.directory.rename_device(id, new_name).await?;
        let (hint, trusted) = self
            .account
            .lookup_peer_context(updated.endpoint_id.as_str());
        Ok(MobileDeviceItem::from_domain(
            &updated,
            hint.and_then(|h| h.relay_url),
            trusted,
        ))
    }

    pub(crate) async fn set_device_favorite_inner(
        &self,
        device_id: &str,
        favorite: bool,
    ) -> Result<MobileDeviceItem, MobileError> {
        let id = parse_device_uuid(device_id)?;
        let updated = self.directory.set_favorite(id, favorite).await?;
        let (hint, trusted) = self
            .account
            .lookup_peer_context(updated.endpoint_id.as_str());
        Ok(MobileDeviceItem::from_domain(
            &updated,
            hint.and_then(|h| h.relay_url),
            trusted,
        ))
    }

    pub(crate) async fn configure_device_wol_inner(
        &self,
        device_id: &str,
        mac_address: Option<String>,
        broadcast_addr: Option<String>,
        port: Option<i32>,
    ) -> Result<MobileDeviceItem, MobileError> {
        let id = parse_device_uuid(device_id)?;
        let wol = match mac_address
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(raw_mac) => {
                let mac = MacAddress::parse(raw_mac)?;
                let mut cfg = WakeOnLanConfig::new(mac);
                if let Some(b) = broadcast_addr.filter(|s| !s.trim().is_empty()) {
                    cfg.broadcast_addr = b.trim().to_owned();
                }
                if let Some(p) = port.filter(|&p| (1..=65535).contains(&p)) {
                    cfg.port = p as u16;
                }
                cfg.validate()?;
                Some(cfg)
            }
            None => None,
        };
        let updated = self.directory.configure_wol(id, wol).await?;
        let (hint, trusted) = self
            .account
            .lookup_peer_context(updated.endpoint_id.as_str());
        Ok(MobileDeviceItem::from_domain(
            &updated,
            hint.and_then(|h| h.relay_url),
            trusted,
        ))
    }

    pub(crate) async fn wake_device_inner(&self, device_id: &str) -> Result<(), MobileError> {
        let id = parse_device_uuid(device_id)?;
        self.directory.wake_device(id).await?;
        self.diagnostics
            .record("wol", format!("已发送局域网唤醒魔术包 device_id={id}"));
        Ok(())
    }

    pub(crate) async fn delete_device_inner(&self, device_id: &str) -> Result<bool, MobileError> {
        let id = parse_device_uuid(device_id)?;
        Ok(self.directory.delete_device(id).await?)
    }

    /// 登录自建服账号：先完成鉴权与 `/api/v1/health` 证书采集，立即重绑自定义中继，
    /// 再采样重绑后的最新本地 UDP 端口与 QAD 公网地址执行设备注册与同步。
    pub(crate) async fn login_account_inner(
        &self,
        server_url: &str,
        username: &str,
        password: &str,
    ) -> Result<MobileAccountSnapshot, MobileError> {
        let dev_name = self.current_device_name();
        self.account
            .authenticate_login(server_url, username, password)
            .await?;
        self.reapply_custom_relay_if_needed().await;
        let local_addr = self.transport_hub.local_peer_address();
        self.account
            .sync_devices_internal(&dev_name, &local_addr)
            .await?;
        Ok(self.account.snapshot())
    }

    /// 注册自建服新账号：先完成鉴权与 `/api/v1/health` 证书采集，立即重绑自定义中继，
    /// 再采样重绑后的最新本地 UDP 端口与 QAD 公网地址执行设备注册与同步。
    pub(crate) async fn register_account_inner(
        &self,
        server_url: &str,
        username: &str,
        password: &str,
        invite_code: Option<&str>,
    ) -> Result<MobileAccountSnapshot, MobileError> {
        let dev_name = self.current_device_name();
        self.account
            .authenticate_register(server_url, username, password, invite_code)
            .await?;
        self.reapply_custom_relay_if_needed().await;
        let local_addr = self.transport_hub.local_peer_address();
        self.account
            .sync_devices_internal(&dev_name, &local_addr)
            .await?;
        Ok(self.account.snapshot())
    }

    /// 退出自建服账号并重置底层中继策略：先吊销服务端主控信任与本地凭据，
    /// 再立即调用 `reapply_custom_relay_if_needed` 解除端点对已退出服务器中继及 QAD 证书的绑定。
    pub(crate) async fn logout_account_inner(&self) -> Result<(), MobileError> {
        self.account.logout().await?;
        self.reapply_custom_relay_if_needed().await;
        Ok(())
    }

    /// 刷新已登录账号设备列表：先尝试刷新健康证书元数据并热重绑自定义中继，
    /// 再采样重绑后的最新 UDP 端口与 QAD 地址上报服务端，避免上报旧套接字端口。
    pub(crate) async fn sync_account_devices_inner(
        &self,
    ) -> Result<Vec<MobileDeviceItem>, MobileError> {
        let dev_name = self.current_device_name();
        self.account.refresh_health_metadata_if_signed_in().await;
        self.reapply_custom_relay_if_needed().await;
        let local_addr = self.transport_hub.local_peer_address();
        self.account
            .sync_devices_internal(&dev_name, &local_addr)
            .await?;
        self.collect_merged_devices().await
    }

    pub(crate) fn save_settings_inner(
        self: Arc<Self>,
        settings: MobileSettings,
    ) -> Result<MobileSettings, MobileError> {
        let mut next_extra = self
            .extra_prefs
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        next_extra.set_interaction_mode(settings.default_interaction_mode);
        next_extra.set_quality_preset(settings.default_quality_preset);
        next_extra.default_landscape = settings.default_landscape;
        next_extra.auto_read_clipboard_assist = settings.auto_read_clipboard_assist;
        next_extra.custom_relay_urls = settings.custom_relay_urls.clone();
        next_extra.access_key = settings.access_key.trim().to_owned();
        self.account
            .api
            .set_access_key(Some(next_extra.access_key.clone()));
        next_extra.save(self.layout.root())?;
        let relay_token = next_extra.access_key.clone();
        *self.extra_prefs.lock().unwrap_or_else(|p| p.into_inner()) = next_extra;

        let rt = Arc::clone(&self);
        self.tokio_rt.block_on(async move {
            let mut current = rt.settings_store.load().await.unwrap_or_else(|_| {
                rt.cached_settings
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .clone()
            });
            let expected_rev = current.revision;
            settings.apply_to_app_settings(&mut current, &rt.client_os);
            let saved = rt
                .settings_store
                .save_if_revision_matches(&current, expected_rev)
                .await?;
            *rt.cached_settings.lock().unwrap_or_else(|p| p.into_inner()) = saved;
            let (policy, hint) = rt.effective_relay_policy_and_hint();
            let _ = rt
                .transport_hub
                .current_transport()
                .apply_relay_policy_with_hint(policy, hint)
                .await;
            // 访问密钥热生效到中继 auth_token（保存/清除都走这里），
            // 否则 API 能通但中继鉴权仍用旧值或为空。
            let _ = rt
                .transport_hub
                .set_relay_auth_token(Some(relay_token))
                .await;
            Ok::<_, MobileError>(())
        })?;
        Ok(self.load_settings())
    }

    pub(crate) fn current_device_name(&self) -> String {
        self.cached_settings
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .device_name
            .clone()
    }

    pub(crate) fn register_live_session(&self, handle: i64, session: &Arc<MobileRemoteSession>) {
        let mut guard = self
            .active_sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        guard.retain(|_, weak| weak.strong_count() > 0);
        guard.insert(handle, Arc::downgrade(session));
    }

    pub(crate) fn unregister_live_session(&self, handle: i64) {
        self.active_sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&handle);
    }

    pub(crate) fn live_sessions(&self) -> Vec<Arc<MobileRemoteSession>> {
        let mut guard = self
            .active_sessions
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let mut out = Vec::new();
        guard.retain(|_, weak| {
            if let Some(strong) = weak.upgrade() {
                out.push(strong);
                true
            } else {
                false
            }
        });
        out
    }
}
