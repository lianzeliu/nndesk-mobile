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
use nndesk_domain::{Device, DeviceStatus};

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
        use std::sync::atomic::Ordering;
        // 合并突发回调（切网时系统常连发多次）：0=空闲 1=已排期/执行中
        // 2=执行中又有新变化。已排期时只置 2，当前轮结束后补跑一轮。
        loop {
            match self.network_rebind_state.load(Ordering::Acquire) {
                0 => {
                    if self
                        .network_rebind_state
                        .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                    {
                        break;
                    }
                }
                _ => {
                    self.network_rebind_state.store(2, Ordering::Release);
                    return;
                }
            }
        }
        let rt_clone = Arc::clone(&self);
        self.tokio_rt.spawn(async move {
            loop {
                // 防抖：等突发回调收敛后再重绑，避免绑到中间态地址。
                tokio::time::sleep(std::time::Duration::from_millis(800)).await;
                rt_clone.lightweight_pool.clear_all().await;
                let (policy, hint) = rt_clone.effective_relay_policy_and_hint();
                let _ = rt_clone.transport_hub.force_rebind(policy, hint).await;
                // 重绑后本机直连地址已变：已登录则立即同步一次，把新地址上报
                // 服务端并刷新主机列表，否则对端仍按旧地址找本机。
                if rt_clone.account.snapshot().signed_in {
                    let dev_name = rt_clone.current_device_name();
                    let local_addr = rt_clone.transport_hub.local_peer_address();
                    let _ = rt_clone
                        .account
                        .sync_devices_internal(&dev_name, &local_addr)
                        .await;
                }
                for sess in rt_clone.live_sessions() {
                    let _ = sess.trigger_network_reconnect().await;
                }
                // 轮内无新变化才收工；有则降回 1 再跑一轮。
                if rt_clone
                    .network_rebind_state
                    .compare_exchange(1, 0, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    break;
                }
                let _ = rt_clone.network_rebind_state.compare_exchange(
                    2,
                    1,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                );
            }
        });
    }

    /// 聚合本地 SQLite 设备簿与自建服缓存地址（同内网直连靠服务器同步的地址提示，无局域网发现）。
    pub(crate) async fn collect_merged_devices(
        &self,
    ) -> Result<Vec<MobileDeviceItem>, MobileError> {
        let local_ep = self.transport_hub.local_peer_address().endpoint_id;
        let saved = self.device_repo.list_devices().await?;
        // 只读同步：账号主机来自内存同步列表；本地库只剩手动保存的其他设备。
        // 本地旧记录若与同步主机同别名不同 endpoint（删配置重生成前的旧机），
        // 隐藏旧记录，列表只剩新机。
        let synced = self.account.synced_devices();
        let synced_aliases: Vec<String> = synced
            .iter()
            .filter_map(|d| d.custom_alias.as_ref().map(|a| a.to_ascii_lowercase()))
            .collect();
        let synced_eps: Vec<String> = synced
            .iter()
            .map(|d| d.endpoint_id.as_str().to_owned())
            .collect();
        let mut list: Vec<Device> = synced;
        list.extend(saved.into_iter().filter(|dev| {
            dev.endpoint_id != local_ep
                && !synced_eps.contains(&dev.endpoint_id.as_str().to_owned())
                && !dev
                    .custom_alias
                    .as_ref()
                    .is_some_and(|a| synced_aliases.contains(&a.to_ascii_lowercase()))
        }));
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
        // 先两处落盘都成功，再应用到内存/API/中继：任一保存失败时
        // 运行态保持旧值，不出现「界面报错但一半已生效」。
        next_extra.save(self.layout.root())?;
        let rt = Arc::clone(&self);
        let saved = self.tokio_rt.block_on(async move {
            let mut current = rt.settings_store.load().await.unwrap_or_else(|_| {
                rt.cached_settings
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .clone()
            });
            let expected_rev = current.revision;
            settings.apply_to_app_settings(&mut current, &rt.client_os);
            rt.settings_store
                .save_if_revision_matches(&current, expected_rev)
                .await
        })?;
        self.account
            .api
            .set_access_key(Some(next_extra.access_key.clone()));
        let relay_token = next_extra.access_key.clone();
        *self.extra_prefs.lock().unwrap_or_else(|p| p.into_inner()) = next_extra;
        *self
            .cached_settings
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = saved;
        let rt = Arc::clone(&self);
        self.tokio_rt.block_on(async move {
            // 先换密钥再换策略，避免新 endpoint 先用旧/空密钥连中继刷 denied。
            let _ = rt
                .transport_hub
                .set_relay_auth_token(Some(relay_token))
                .await;
            let (policy, hint) = rt.effective_relay_policy_and_hint();
            let _ = rt
                .transport_hub
                .current_transport()
                .apply_relay_policy_with_hint(policy, hint)
                .await;
        });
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
