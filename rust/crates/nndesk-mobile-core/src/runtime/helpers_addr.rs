//! `MobileCoreRuntime` 地址去重排序、中继策略推导与工具连接复用辅助模块（由 `helpers.rs` 聚合重导出）。
//!
//! @author kongweiguang

use std::{
    net::{IpAddr, SocketAddr},
    sync::{Arc, Weak},
};

use nndesk_application::ports::{
    storage::DeviceRepository,
    transport::{PeerAddress, PeerTransport, RelayPolicy},
};
use nndesk_domain::DeviceId;
use nndesk_transport::{CustomRelayHint, parse_share_ticket};
use uuid::Uuid;

use crate::{
    assist_parser::normalize_custom_alias,
    error::MobileError,
    runtime::MobileCoreRuntime,
    types::{MobileToolTarget, alternate_auth_kind_once, resolve_auth_wire_credential},
};

impl MobileCoreRuntime {
    /// 解析 `MobileToolTarget` 并优先复用同目标活跃远控会话连接，未命中时建立免视频 Plane 0+3 轻量连接。
    pub(crate) async fn resolve_tool_transport(
        &self,
        target: &MobileToolTarget,
    ) -> Result<Arc<dyn PeerTransport>, MobileError> {
        if let Some(handle) = target.active_session_handle
            && let Some(sess) = self
                .active_sessions
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(&handle)
                .and_then(Weak::upgrade)
            && let Some(transport) = sess.active_transport()
        {
            return Ok(transport);
        }

        let peer = self
            .resolve_peer_address(
                &target.ticket_or_endpoint,
                &target.direct_addrs,
                target.relay_url.as_deref(),
            )
            .await?;
        for sess in self.live_sessions() {
            if sess.target_endpoint() == peer.endpoint_id
                && let Some(transport) = sess.active_transport()
            {
                return Ok(transport);
            }
        }

        // 与远控会话一致：6 位纯数字凭据鉴权失败时换另一种类型重试一次
        // （临时 PIN 与 6 位数字无人值守密码外观不可区分）。
        let mut auth_kind = target.auth_kind;
        let mut tried_alternate = false;
        loop {
            match self
                .lightweight_pool
                .get_or_connect(
                    &self.transport_hub,
                    self.tokio_rt.handle(),
                    peer.clone(),
                    auth_kind.into(),
                    resolve_auth_wire_credential(auth_kind, &target.credential),
                    self.current_device_name(),
                )
                .await
            {
                Ok(transport) => return Ok(transport),
                Err(err) => {
                    let mobile_err = MobileError::from(err);
                    match alternate_auth_kind_once(
                        auth_kind,
                        &target.credential,
                        &mut tried_alternate,
                    ) {
                        Some(alt) if matches!(mobile_err, MobileError::AuthFailed { .. }) => {
                            auth_kind = alt;
                        }
                        _ => return Err(mobile_err),
                    }
                }
            }
        }
    }

    /// 合并分享票据、入参直传地址、本地设备簿与自建服云端缓存，构造多网卡 `PeerAddress`。
    ///
    /// 设计原因与约束：严格将私网 LAN 地址排在陈旧公网 WAN 地址之前，
    /// 避免局域网同网段场景因云端缓存的旧公网地址占先导致打洞绕路或握手变慢。
    pub(crate) async fn resolve_peer_address(
        &self,
        ticket_or_endpoint: &str,
        extra_direct: &[String],
        extra_relay: Option<&str>,
    ) -> Result<PeerAddress, MobileError> {
        // 自定义 ID（1–20 位、非 nnd1: 票据）：先经服务端免登录 resolve 解析，
        // 不能直接当 endpoint_id 校验（短 ID 会被 8–128 长度规则拦下）。
        // 真实 endpoint_id 远长于 20 位，不会误判。
        let trimmed = ticket_or_endpoint.trim();
        // 设备列表点选传的是缓存 endpoint：主机删配置重生成后 endpoint 已变，
        // 死磕缓存永远连不上。本地记录带自定义 ID 时先按 ID 重新解析拿新 endpoint，
        // 解析失败才回退缓存 endpoint（离线/旧服务端不阻断原有路径）。
        let cached_alias = if !trimmed.starts_with("nnd1:")
            && normalize_custom_alias(trimmed).is_none()
        {
            match self.account.synced_alias_for_endpoint(trimmed) {
                Some(alias) => normalize_custom_alias(&alias),
                None => self
                    .device_repo
                    .list_devices()
                    .await
                    .ok()
                    .and_then(|devs| {
                        devs.into_iter()
                            .find(|d| d.endpoint_id.as_str() == trimmed)
                            .and_then(|d| d.custom_alias)
                    })
                    .and_then(|a| normalize_custom_alias(&a)),
            }
        } else {
            None
        };
        let mut addr = if let Some(alias) = cached_alias {
            let fallback = self
                .extra_prefs
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .custom_relay_urls
                .first()
                .cloned();
            match self
                .account
                .resolve_alias_peer(&alias, fallback.as_deref())
                .await
            {
                Ok(resolved) => resolved,
                Err(_) => parse_share_ticket(trimmed)?.address,
            }
        } else if !trimmed.starts_with("nnd1:")
            && let Some(alias) = normalize_custom_alias(trimmed)
        {
            // 手动输自定义 ID 连接 = 重新添加：恢复被本地隐藏的同步主机显示。
            self.unhide_synced_alias(&alias);
            let fallback = self
                .extra_prefs
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .custom_relay_urls
                .first()
                .cloned();
            self.account
                .resolve_alias_peer(&alias, fallback.as_deref())
                .await?
        } else {
            parse_share_ticket(trimmed)?.address
        };
        if addr.relay_url.is_none()
            && let Some(r) = extra_relay.map(str::trim).filter(|s| !s.is_empty())
        {
            addr.relay_url = Some(r.to_owned());
        }

        let mut saved_addrs = Vec::new();
        if let Ok(saved_devices) = self.device_repo.list_devices().await {
            for dev in saved_devices
                .into_iter()
                .filter(|d| d.endpoint_id == addr.endpoint_id)
            {
                saved_addrs.extend(dev.lan_addresses);
            }
        }

        let (acct_hint, _) = self.account.lookup_peer_context(addr.endpoint_id.as_str());
        let mut cloud_addrs = Vec::new();
        if let Some(hint) = acct_hint {
            cloud_addrs = hint.direct_addrs;
            if addr.relay_url.is_none() {
                addr.relay_url = hint.relay_url;
            }
        }

        addr.direct_addrs = merge_and_prioritize_direct_addrs(&[
            &addr.direct_addrs,
            extra_direct,
            &saved_addrs,
            &cloud_addrs,
        ]);

        if addr.relay_url.is_none() {
            let (adv_relay, _) = self.account.advertised_custom_relay();
            addr.relay_url = adv_relay;
        }
        Ok(addr)
    }

    pub(crate) fn effective_relay_policy_and_hint(&self) -> (RelayPolicy, CustomRelayHint) {
        let policy = self
            .cached_settings
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .relay_policy
            .clone();
        let (adv_url, adv_hint) = self.account.advertised_custom_relay();
        let (policy, mut hint) = resolve_effective_relay_policy_and_hint(policy, adv_url, adv_hint);
        // 访问密钥每次都显式注入 hint：热切换/切网重绑不依赖底层保留旧 token，
        // 杜绝时而 token_len=0 被中继拒绝。
        let key = self
            .extra_prefs
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .access_key
            .trim()
            .to_owned();
        hint.auth_token = if key.is_empty() { None } else { Some(key) };
        (policy, hint)
    }

    pub(crate) async fn reapply_custom_relay_if_needed(&self) {
        let (policy, hint) = self.effective_relay_policy_and_hint();
        let _ = self
            .transport_hub
            .current_transport()
            .apply_relay_policy_with_hint(policy, hint)
            .await;
    }

    /// 返回当前账号管理器对外通告的自建中继 URL 与 QAD 证书提示（仅 Rust 侧测试/诊断观测，不导出至 UniFFI）。
    pub fn advertised_custom_relay(&self) -> (Option<String>, CustomRelayHint) {
        self.account.advertised_custom_relay()
    }

    /// 返回当前账号是否处于兼容旧版服务端只读降级模式（仅 Rust 侧测试/诊断观测，不导出至 UniFFI）。
    pub fn is_legacy_server_mode(&self) -> bool {
        self.account.is_legacy_server_mode()
    }

    /// 返回当前底层传输端点生效的 `CustomRelayHint` 快照（仅 Rust 侧测试/诊断观测，不导出至 UniFFI）。
    pub fn active_transport_custom_relay_hint(&self) -> CustomRelayHint {
        self.transport_hub.current_transport().custom_relay_hint()
    }
}

/// 判断用户配置的自定义中继 URL 列表中是否包含自建服通告的 `adv_url`（忽略首尾空白、末尾 `/` 与大小写）。
pub fn urls_contain_relay(urls: &[String], adv_url: &str) -> bool {
    let target = adv_url.trim().trim_end_matches('/');
    if target.is_empty() {
        return false;
    }
    urls.iter()
        .any(|u| u.trim().trim_end_matches('/').eq_ignore_ascii_case(target))
}

/// 统一计算生效的 `(RelayPolicy, CustomRelayHint)` 组合（冷启动装配与运行期热切换共享单一真值）。
///
/// 设计原因与约束：当用户显式配置了 `RelayPolicy::Custom(urls)` 时，仅在 `urls` 确实包含自建服通告的
/// `adv_url` 时才附加自建服 `adv_hint`（QAD 端口与自签证书固定），严防错误证书/端口污染无关第三方中继。
pub fn resolve_effective_relay_policy_and_hint(
    policy: RelayPolicy,
    adv_url: Option<String>,
    adv_hint: CustomRelayHint,
) -> (RelayPolicy, CustomRelayHint) {
    match policy {
        RelayPolicy::Custom(urls) => {
            let matched = adv_url
                .as_deref()
                .is_some_and(|adv| urls_contain_relay(&urls, adv));
            let hint = if matched {
                adv_hint
            } else {
                CustomRelayHint::default()
            };
            (RelayPolicy::Custom(urls), hint)
        }
        RelayPolicy::Disabled => (RelayPolicy::Disabled, CustomRelayHint::default()),
    }
}

/// 按「私网/LAN 直连地址 -> 公网/陈旧 WAN 地址」的优先级去重合并候选直连地址。
pub fn merge_and_prioritize_direct_addrs(other_sources: &[&[String]]) -> Vec<String> {
    let mut out = Vec::new();
    for source in other_sources {
        for raw in *source {
            if is_lan_or_local_socket_addr(raw) {
                push_unique_direct_addr(&mut out, raw);
            }
        }
    }
    for source in other_sources {
        for raw in *source {
            if !is_lan_or_local_socket_addr(raw) {
                push_unique_direct_addr(&mut out, raw);
            }
        }
    }
    out
}

fn is_lan_or_local_socket_addr(raw: &str) -> bool {
    let Ok(sock) = raw.trim().parse::<SocketAddr>() else {
        return false;
    };
    match sock.ip() {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
    }
}

pub(crate) fn parse_device_uuid(raw: &str) -> Result<DeviceId, MobileError> {
    let parsed = Uuid::parse_str(raw.trim())
        .map_err(|err| MobileError::invalid_arg(format!("非法设备 UUID `{raw}`：{err}")))?;
    Ok(DeviceId(parsed))
}

fn push_unique_direct_addr(out: &mut Vec<String>, candidate: &str) {
    let trimmed = candidate.trim();
    if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
        out.push(trimmed.to_owned());
    }
}
