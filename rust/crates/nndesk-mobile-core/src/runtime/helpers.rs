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
    server_client::MachinePatch,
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

    /// 后台单飞合并执行 Wi-Fi ↔ 5G 切网端点重绑与活跃远控会话平滑重连：
    /// 连续切网通知仅推进 `network_change_epoch`，由唯一在途任务循环收敛至最新网络，
    /// 避免并发 `force_rebind` 互相销毁新端点；重绑完成后立即经 `network_ready_notify` 0ms 唤醒等待中的重连循环。
    pub(crate) fn handle_network_changed_bg(self: Arc<Self>) {
        use std::sync::atomic::Ordering;

        struct NetworkChangeInFlightGuard {
            runtime: Arc<MobileCoreRuntime>,
            armed: bool,
        }
        impl Drop for NetworkChangeInFlightGuard {
            fn drop(&mut self) {
                if self.armed {
                    self.runtime
                        .network_change_in_flight
                        .store(false, Ordering::SeqCst);
                }
            }
        }

        // Dekker 协议双向均使用 SeqCst，避免 ARM64 StoreLoad 重排导致尾部切网通知丢失。
        self.network_change_epoch.fetch_add(1, Ordering::SeqCst);
        if self.network_change_in_flight.swap(true, Ordering::SeqCst) {
            return;
        }
        self.diagnostics.record(
            "network",
            "收到宿主网络切换通知，启动单飞端点重绑与会话平滑重连",
        );
        let rt_clone = Arc::clone(&self);
        self.tokio_rt.spawn(async move {
            let mut guard = NetworkChangeInFlightGuard {
                runtime: Arc::clone(&rt_clone),
                armed: true,
            };
            loop {
                let observed_epoch = rt_clone.network_change_epoch.load(Ordering::SeqCst);
                let pre_rebind_sessions: Vec<(
                    Arc<MobileRemoteSession>,
                    nndesk_domain::SessionGeneration,
                )> = rt_clone
                    .live_sessions()
                    .into_iter()
                    .map(|sess| {
                        let generation = sess.orchestrator.snapshot().generation;
                        (sess, generation)
                    })
                    .collect();
                rt_clone.lightweight_pool.clear_all().await;
                let (policy, hint) = rt_clone.effective_relay_policy_and_hint();
                if let Err(err) = rt_clone.transport_hub.force_rebind(policy, hint).await {
                    rt_clone
                        .diagnostics
                        .record("network", format!("切网重绑端点异常：{err}"));
                }
                // 先推进已重绑代次再唤醒等待者，消除退避循环中的 lost-wakeup 窗口。
                rt_clone
                    .network_rebound_epoch
                    .fetch_add(1, Ordering::SeqCst);
                rt_clone.network_ready_notify.notify_waiters();
                // 切网后已登录则立即同步一次：重报信任并刷新账号机器列表
                // （手机不注册设备行、不上报本机地址）。失败记入账号摘要透出。
                if rt_clone.account.snapshot().signed_in {
                    let _ = rt_clone.account.sync_devices_internal().await;
                }
                for (sess, old_gen) in pre_rebind_sessions {
                    crate::session::network_reconnect::spawn_network_auto_reconnect(
                        sess,
                        Some(old_gen),
                    );
                }
                if rt_clone.network_change_epoch.load(Ordering::SeqCst) == observed_epoch {
                    guard.armed = false;
                    rt_clone
                        .network_change_in_flight
                        .store(false, Ordering::SeqCst);
                    if rt_clone.network_change_epoch.load(Ordering::SeqCst) == observed_epoch {
                        break;
                    }
                    // 在释放单飞标志前又有新切网到来：尝试重新接管，避免尾部通知丢失。
                    if rt_clone
                        .network_change_in_flight
                        .swap(true, Ordering::SeqCst)
                    {
                        break;
                    }
                    guard.armed = true;
                }
            }
        });
    }

    /// 聚合账号同步机器（只读内存列表）与本地「其他设备」：
    /// 已登录机器进我的设备（免密标记），已退出但有自定义 ID 的内存条目进其他设备
    /// （无免密标记，连接走 ID resolve + 密码）。
    /// 本地隐藏只用于其他设备：本地行与同步/已退出内存条目同 endpoint 时隐藏本地行
    /// （同一台机不双卡，内存条目带最新在线状态）；不跟 alias 走——同 alias 不同
    /// endpoint 的本地行仍作为其他设备显示，由用户自行删除，不自动迁移/删除。
    pub(crate) async fn collect_merged_devices(
        &self,
    ) -> Result<Vec<MobileDeviceItem>, MobileError> {
        let local_ep = self.transport_hub.local_peer_address().endpoint_id;
        let saved = self.device_repo.list_devices().await?;
        let mut list: Vec<Device> = self.account.synced_devices();
        list.extend(self.account.logged_out_devices());
        let memory_eps: std::collections::HashSet<String> = list
            .iter()
            .map(|d| d.endpoint_id.as_str().to_owned())
            .collect();
        list.extend(saved.into_iter().filter(|dev| {
            dev.endpoint_id != local_ep && !memory_eps.contains(dev.endpoint_id.as_str())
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

    /// 同步机器转卡片 DTO（带账号寻址提示与免密标记）。
    fn synced_item(&self, dev: &Device) -> MobileDeviceItem {
        let (hint, trusted) = self.account.lookup_peer_context(dev.endpoint_id.as_str());
        MobileDeviceItem::from_domain(dev, hint.and_then(|h| h.relay_url), trusted)
    }

    pub(crate) async fn rename_device_inner(
        &self,
        device_id: &str,
        new_name: String,
    ) -> Result<MobileDeviceItem, MobileError> {
        // 同步卡改名回写服务端（PATCH 按指纹），失败上抛不假报；其他设备改本地库。
        if self.account.synced_device_by_id(device_id).is_some() {
            let name = new_name.trim().to_owned();
            if name.is_empty() {
                return Err(MobileError::invalid_arg("电脑名称不能为空"));
            }
            let updated = self
                .account
                .patch_synced_machine(
                    device_id,
                    MachinePatch {
                        name: Some(name),
                        ..Default::default()
                    },
                )
                .await?;
            return Ok(self.synced_item(&updated));
        }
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
        if self.account.synced_device_by_id(device_id).is_some() {
            let updated = self
                .account
                .patch_synced_machine(
                    device_id,
                    MachinePatch {
                        favorite: Some(favorite),
                        ..Default::default()
                    },
                )
                .await?;
            return Ok(self.synced_item(&updated));
        }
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
        // 同步卡删除 = 服务端真删（DELETE 按指纹），失败上抛；
        // 其他设备按本地库删除结果如实返回，不存在返回 false，UI 不得假报成功。
        if self.account.synced_device_by_id(device_id).is_some() {
            return self.account.delete_synced_machine(device_id).await;
        }
        let id = parse_device_uuid(device_id)?;
        Ok(self.directory.delete_device(id).await?)
    }

    /// 登录自建服账号：鉴权后重绑自定义中继，再上报信任并只读同步机器列表。
    /// 空访问密钥时不发同步请求（填好密钥保存后自动同步）；同步失败上抛界面报错。
    pub(crate) async fn login_account_inner(
        &self,
        server_url: &str,
        username: &str,
        password: &str,
    ) -> Result<MobileAccountSnapshot, MobileError> {
        self.account
            .authenticate_login(server_url, username, password)
            .await?;
        self.reapply_custom_relay_if_needed().await;
        if self.account.access_key_configured() {
            self.account.sync_devices_internal().await?;
        }
        Ok(self.account.snapshot())
    }

    /// 注册自建服新账号：鉴权后重绑自定义中继，再上报信任并只读同步机器列表。
    pub(crate) async fn register_account_inner(
        &self,
        server_url: &str,
        username: &str,
        password: &str,
        invite_code: Option<&str>,
    ) -> Result<MobileAccountSnapshot, MobileError> {
        self.account
            .authenticate_register(server_url, username, password, invite_code)
            .await?;
        self.reapply_custom_relay_if_needed().await;
        if self.account.access_key_configured() {
            self.account.sync_devices_internal().await?;
        }
        Ok(self.account.snapshot())
    }

    /// 退出自建服账号并重置底层中继策略：先撤销服务端信任与本地凭据，
    /// 再立即调用 `reapply_custom_relay_if_needed` 解除端点对已退出服务器中继及 QAD 证书的绑定。
    pub(crate) async fn logout_account_inner(&self) -> Result<(), MobileError> {
        self.account.logout().await?;
        self.reapply_custom_relay_if_needed().await;
        Ok(())
    }

    /// 刷新已登录账号机器列表：先刷新健康证书元数据并热重绑自定义中继，
    /// 再上报信任并只读拉列表；失败上抛，界面报错不吞。
    pub(crate) async fn sync_account_devices_inner(
        &self,
    ) -> Result<Vec<MobileDeviceItem>, MobileError> {
        self.account.refresh_health_metadata_if_signed_in().await;
        self.reapply_custom_relay_if_needed().await;
        self.account.sync_devices_internal().await?;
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
        let old_access_key = next_extra.access_key.trim().to_owned();
        next_extra.access_key = settings.access_key.trim().to_owned();
        let access_key_changed = old_access_key != next_extra.access_key;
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
            let base = current.clone();
            settings.apply_to_app_settings(&mut current, &rt.client_os);
            rt.settings_store.save_merged(&base, &current).await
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
        if access_key_changed {
            // 密钥变更/清空：旧同步态立即作废（在途旧同步代次校验丢弃），
            // 旧主机/信任不残留；填好新密钥且已登录则自动同步，不等手动刷新。
            self.account.clear_synced_state();
            if !self
                .extra_prefs
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .access_key
                .trim()
                .is_empty()
                && self.account.snapshot().signed_in
            {
                let rt = Arc::clone(&self);
                self.tokio_rt.spawn(async move {
                    // 自动同步失败记入账号摘要透出界面，不静默吞掉。
                    let _ = rt.account.sync_devices_internal().await;
                });
            }
        }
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
