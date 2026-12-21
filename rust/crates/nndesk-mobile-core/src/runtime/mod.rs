//! 移动端组合根与全局运行时（`MobileCoreRuntime`）：
//! 统一暴露给 Kotlin `bridge/` 层的 UniFFI 顶层入口，内部实现委托给 `bootstrap`、`helpers` 与 `control_rpc` 子模块。
//!
//! @author kongweiguang

pub mod bootstrap;
pub mod control_rpc;
pub mod diagnostics;
pub mod diagnostics_local;
pub mod helpers;
pub mod lightweight_pool;
mod lightweight_pump;
pub mod tool_dispatch;
pub mod transport_hub;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, Mutex, Weak},
};

use nndesk_application::{directory::DeviceDirectoryService, ports::storage::AppSettings};
use nndesk_infrastructure::{DataDirLayout, SqliteDeviceRepository, TomlSettingsStore};

use crate::{
    account_manager::MobileAccountManager,
    assist_parser::{RecentPeersStore, parse_assist_input_standalone},
    error::MobileError,
    runtime::lightweight_pool::{LightweightTransportPool, MobileTransportHub},
    security_adapter::{DiagnosticLogBuffer, MobileExtraPrefs},
    session::MobileRemoteSession,
    tools::{
        MobileFileTransferClient, MobilePortForwardClient,
        port_forward_client::check_local_tcp_port_standalone,
    },
    types::{
        MobileAccountSnapshot, MobileConnectRequest, MobileDeviceItem, MobileDeviceOs,
        MobileLinkDiagnosis, MobileLocalPortCheck, MobileMasterKeyProvider,
        MobileParsedAssistInput, MobilePortForwardListener, MobileRecentPeer, MobileRemoteAppItem,
        MobileRuntimeConfig, MobileServerProbe, MobileSessionListener, MobileSettings,
        MobileToolTarget, MobileTransferListener,
    },
};

/// 移动端核心运行时句柄（UniFFI 导出对象）。
#[derive(uniffi::Object)]
pub struct MobileCoreRuntime {
    pub(crate) tokio_rt: Arc<tokio::runtime::Runtime>,
    pub(crate) layout: DataDirLayout,
    pub(crate) cache_dir: PathBuf,
    pub(crate) client_os: String,
    pub(crate) settings_store: Arc<TomlSettingsStore>,
    pub(crate) cached_settings: Mutex<AppSettings>,
    pub(crate) extra_prefs: Mutex<MobileExtraPrefs>,
    pub(crate) device_repo: Arc<SqliteDeviceRepository>,
    pub(crate) directory: Arc<DeviceDirectoryService>,
    pub(crate) recent_peers: Arc<RecentPeersStore>,
    pub(crate) diagnostics: Arc<DiagnosticLogBuffer>,
    pub(crate) transport_hub: Arc<MobileTransportHub>,
    pub(crate) account: Arc<MobileAccountManager>,
    pub(crate) lightweight_pool: Arc<LightweightTransportPool>,
    pub(crate) active_sessions: Mutex<BTreeMap<i64, Weak<MobileRemoteSession>>>,
}

#[uniffi::export]
impl MobileCoreRuntime {
    /// 创建并初始化移动端共享内核：加载或生成持久 Ed25519 身份、绑定纯主控 QUIC 端点并后台恢复登录态。
    #[uniffi::constructor]
    pub fn create(
        config: MobileRuntimeConfig,
        key_provider: Arc<dyn MobileMasterKeyProvider>,
    ) -> Result<Arc<Self>, MobileError> {
        Self::bootstrap_instance(config, key_provider)
    }

    /// 返回本机持久 Iroh 节点 `EndpointIdentity` 字符串。
    pub fn local_endpoint_id(&self) -> String {
        self.transport_hub
            .local_peer_address()
            .endpoint_id
            .as_str()
            .to_owned()
    }

    /// 返回宿主注入的临时缓存目录路径（供文件下载分享与上传暂存使用）。
    pub fn cache_dir_path(&self) -> String {
        self.cache_dir.to_string_lossy().into_owned()
    }

    /// 返回当前运行时生效的移动端操作系统标识（`"ios"` 或 `"android"`）。
    pub fn client_os(&self) -> String {
        self.client_os.clone()
    }

    /// 供 Android `ConnectivityManager` 在 Wi-Fi ↔ 5G 切网时主动调用，重绑端点并触发会话平滑重连。
    pub fn notify_network_changed(self: Arc<Self>) {
        self.handle_network_changed_bg();
    }

    /// 返回合并后的「设备」列表（收藏置顶 -> 在线优先，绝不含本机自身）。
    pub fn list_devices(&self) -> Result<Vec<MobileDeviceItem>, MobileError> {
        self.tokio_rt.block_on(self.collect_merged_devices())
    }

    /// 智能拆填单框或剪贴板中的 `nnd1:` 分享口令与 6 位临时 PIN。
    pub fn parse_assist_input(&self, raw_text: String) -> MobileParsedAssistInput {
        parse_assist_input_standalone(raw_text)
    }

    /// 查询最近连接胶囊列表。
    pub fn list_recent_peers(&self) -> Vec<MobileRecentPeer> {
        self.recent_peers.list()
    }

    /// 保存或更新一条最近连接胶囊记录（支持切换星标）。
    pub fn save_recent_peer(
        &self,
        endpoint_id: String,
        display_name: String,
        ticket_or_id: String,
        os: MobileDeviceOs,
        starred: Option<bool>,
    ) -> Result<Vec<MobileRecentPeer>, MobileError> {
        self.recent_peers
            .upsert(&endpoint_id, &display_name, &ticket_or_id, os, starred)
    }

    /// 移除单条最近连接胶囊。
    pub fn remove_recent_peer(
        &self,
        endpoint_id: String,
    ) -> Result<Vec<MobileRecentPeer>, MobileError> {
        self.recent_peers.remove(&endpoint_id)
    }

    /// 清空全部最近连接记录。
    pub fn clear_recent_peers(&self) -> Result<(), MobileError> {
        self.recent_peers.clear()
    }

    /// 重命名本地设备簿中的指定设备。
    pub async fn rename_device(
        self: Arc<Self>,
        device_id: String,
        new_name: String,
    ) -> Result<MobileDeviceItem, MobileError> {
        let rt = Arc::clone(&self);
        self.spawn_on_tokio(async move { rt.rename_device_inner(&device_id, new_name).await })
            .await
    }

    /// 切换指定设备的收藏置顶状态。
    pub async fn set_device_favorite(
        self: Arc<Self>,
        device_id: String,
        favorite: bool,
    ) -> Result<MobileDeviceItem, MobileError> {
        let rt = Arc::clone(&self);
        self.spawn_on_tokio(async move { rt.set_device_favorite_inner(&device_id, favorite).await })
            .await
    }

    /// 配置或清除设备的局域网唤醒（Wake-on-LAN）MAC 与广播参数。
    pub async fn configure_device_wol(
        self: Arc<Self>,
        device_id: String,
        mac_address: Option<String>,
        broadcast_addr: Option<String>,
        port: Option<i32>,
    ) -> Result<MobileDeviceItem, MobileError> {
        let rt = Arc::clone(&self);
        self.spawn_on_tokio(async move {
            rt.configure_device_wol_inner(&device_id, mac_address, broadcast_addr, port)
                .await
        })
        .await
    }

    /// 向配置了 WoL 的离线电脑发送 102 字节唤醒魔术包。
    pub async fn wake_device(self: Arc<Self>, device_id: String) -> Result<(), MobileError> {
        let rt = Arc::clone(&self);
        self.spawn_on_tokio(async move { rt.wake_device_inner(&device_id).await })
            .await
    }

    /// 从本地设备簿删除指定设备。
    pub async fn delete_device(self: Arc<Self>, device_id: String) -> Result<bool, MobileError> {
        let rt = Arc::clone(&self);
        self.spawn_on_tokio(async move { rt.delete_device_inner(&device_id).await })
            .await
    }

    /// 探测自建 `nndesk-server` 健康状态与网络延迟。
    pub async fn probe_server(
        self: Arc<Self>,
        server_url: String,
    ) -> Result<MobileServerProbe, MobileError> {
        let rt = Arc::clone(&self);
        self.spawn_on_tokio(async move { rt.account.probe_server(&server_url).await })
            .await
    }

    /// 登录自建服务器账号并自动同步受控主机列表与中继配置。
    pub async fn login_account(
        self: Arc<Self>,
        server_url: String,
        username: String,
        password: String,
    ) -> Result<MobileAccountSnapshot, MobileError> {
        let rt = Arc::clone(&self);
        self.spawn_on_tokio(async move {
            rt.login_account_inner(&server_url, &username, &password)
                .await
        })
        .await
    }

    /// 注册自建服务器账号并自动同步受控主机列表。
    pub async fn register_account(
        self: Arc<Self>,
        server_url: String,
        username: String,
        password: String,
        invite_code: Option<String>,
    ) -> Result<MobileAccountSnapshot, MobileError> {
        let rt = Arc::clone(&self);
        self.spawn_on_tokio(async move {
            rt.register_account_inner(&server_url, &username, &password, invite_code.as_deref())
                .await
        })
        .await
    }

    /// 退出账号登录并立即从服务端吊销本机免密主控信任。
    pub async fn logout_account(self: Arc<Self>) -> Result<(), MobileError> {
        let rt = Arc::clone(&self);
        self.spawn_on_tokio(async move { rt.logout_account_inner().await })
            .await
    }

    /// 立即向自建服刷新本机主控状态并拉取最新受控电脑列表。
    pub async fn sync_account_devices(
        self: Arc<Self>,
    ) -> Result<Vec<MobileDeviceItem>, MobileError> {
        let rt = Arc::clone(&self);
        self.spawn_on_tokio(async move { rt.sync_account_devices_inner().await })
            .await
    }

    /// 读取当前账号登录与同步状态快照。
    pub fn account_snapshot(&self) -> MobileAccountSnapshot {
        self.account.snapshot()
    }

    /// 读取当前生效的移动端偏好设置。
    pub fn load_settings(&self) -> MobileSettings {
        self.load_settings_snapshot()
    }

    /// 持久化保存设置并实时热更新底层中继策略。
    pub fn save_settings(
        self: Arc<Self>,
        settings: MobileSettings,
    ) -> Result<MobileSettings, MobileError> {
        self.save_settings_inner(settings)
    }

    /// 导出脱敏诊断报告文本。
    pub fn export_diagnostic_logs(&self) -> String {
        let short_ep = self
            .transport_hub
            .local_peer_address()
            .endpoint_id
            .short_label();
        let relay = self.transport_hub.relay_summary();
        self.diagnostics.export_report(&short_ep, &relay)
    }

    /// 发起远程桌面全功能会话并返回 `MobileRemoteSession` 控制句柄。
    pub async fn connect_session(
        self: Arc<Self>,
        req: MobileConnectRequest,
        listener: Arc<dyn MobileSessionListener>,
    ) -> Result<Arc<MobileRemoteSession>, MobileError> {
        let rt = Arc::clone(&self);
        self.spawn_on_tokio(
            async move { MobileRemoteSession::connect_new(rt, req, listener).await },
        )
        .await
    }

    /// 一键优雅断开全部活跃远控会话（供前台服务 `onTaskRemoved` 兜底调用）。
    pub async fn disconnect_all_sessions(self: Arc<Self>, reason: String) {
        let rt = Arc::clone(&self);
        let _ = self
            .spawn_on_tokio(async move {
                for sess in rt.live_sessions() {
                    let _ = sess.disconnect_inner(&reason).await;
                }
                rt.lightweight_pool.clear_all().await;
                Ok::<_, MobileError>(())
            })
            .await;
    }

    /// 枚举目标电脑已安装桌面应用列表（自动优先复用活跃远控会话，否则建立免视频 Plane 0 轻量连接）。
    pub async fn list_remote_apps(
        self: Arc<Self>,
        target: MobileToolTarget,
    ) -> Result<Vec<MobileRemoteAppItem>, MobileError> {
        let rt = Arc::clone(&self);
        self.spawn_on_tokio(async move { rt.list_remote_apps_inner(&target).await })
            .await
    }

    /// 枚举目标电脑增强应用目录（V2：含英文名、运行态与可见窗口标题，运行中置顶；旧版被控端自动平滑降级 V1）。
    pub async fn list_remote_apps_v2(
        self: Arc<Self>,
        target: MobileToolTarget,
    ) -> Result<Vec<MobileRemoteAppItem>, MobileError> {
        let rt = Arc::clone(&self);
        self.spawn_on_tokio(async move { rt.list_remote_apps_v2_inner(&target).await })
            .await
    }

    /// 针对指定活跃远控会话句柄执行 1.5s 无感白话链路诊断，返回 8 分支归因、直连规则与 AI 排障提示词。
    pub async fn diagnose_session_link(
        self: Arc<Self>,
        session_handle: i64,
    ) -> Result<MobileLinkDiagnosis, MobileError> {
        let rt = Arc::clone(&self);
        self.spawn_on_tokio(async move {
            rt.diagnose_session_link_by_handle_inner(session_handle)
                .await
        })
        .await
    }

    /// 针对指定远端设备执行 1.5s 无感白话链路诊断（优先复用活跃会话，否则走免视频轻量连接）。
    pub async fn diagnose_device_link(
        self: Arc<Self>,
        target: MobileToolTarget,
    ) -> Result<MobileLinkDiagnosis, MobileError> {
        let rt = Arc::clone(&self);
        self.spawn_on_tokio(async move { rt.diagnose_device_link_inner(&target).await })
            .await
    }

    /// 面向「我的」页的无目标本机网络环境体检（无需远端凭据即可检测本机 NAT/IPv6/TUN/代理并生成规则与 AI 提示词）。
    pub async fn diagnose_local_link(self: Arc<Self>) -> Result<MobileLinkDiagnosis, MobileError> {
        let rt = Arc::clone(&self);
        self.spawn_on_tokio(async move { rt.diagnose_local_link_inner().await })
            .await
    }

    /// 一键拉起目标电脑上的指定桌面应用（支持设备详情页免视频预拉起或活跃会话内启动）。
    pub async fn launch_remote_app(
        self: Arc<Self>,
        target: MobileToolTarget,
        app: MobileRemoteAppItem,
    ) -> Result<(), MobileError> {
        let rt = Arc::clone(&self);
        self.spawn_on_tokio(async move { rt.launch_remote_app_inner(&target, app).await })
            .await
    }

    /// 检测手机本地 `127.0.0.1:<preferred_port>` 是否可绑定监听，并自动推荐可用空闲端口。
    pub fn check_local_tcp_port(&self, preferred_port: i32) -> MobileLocalPortCheck {
        check_local_tcp_port_standalone(preferred_port, &BTreeSet::new())
    }

    /// 打开流式双向文件浏览与传输客户端。
    pub async fn open_file_transfer_client(
        self: Arc<Self>,
        target: MobileToolTarget,
        listener: Arc<dyn MobileTransferListener>,
    ) -> Result<Arc<MobileFileTransferClient>, MobileError> {
        let rt = Arc::clone(&self);
        self.spawn_on_tokio(
            async move { MobileFileTransferClient::open(rt, target, listener).await },
        )
        .await
    }

    /// 打开移动端本地 TCP 端口映射客户端（Plane 3 `PortForward`）。
    pub async fn open_port_forward_client(
        self: Arc<Self>,
        target: MobileToolTarget,
        listener: Arc<dyn MobilePortForwardListener>,
    ) -> Result<Arc<MobilePortForwardClient>, MobileError> {
        let rt = Arc::clone(&self);
        self.spawn_on_tokio(
            async move { MobilePortForwardClient::open(rt, target, listener).await },
        )
        .await
    }
}
