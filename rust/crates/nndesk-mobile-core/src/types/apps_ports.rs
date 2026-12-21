//! 远端电脑已安装应用「快速启动」与 Plane 3 本地 TCP「端口映射」UniFFI 跨语言契约。
//!
//! @author kongweiguang

use nndesk_protocol::{AppCatalogEntryV2, InstalledAppDescriptor};

/// 远端受控电脑可快速启动的已安装桌面应用或自定义启动项（V2 兼容扩展英文名、运行态与可见窗口标题）。
#[derive(Clone, Debug, Default, Eq, PartialEq, uniffi::Record)]
pub struct MobileRemoteAppItem {
    /// 应用展示名称（如 `"微信"` 或 `"Visual Studio Code"`）。
    pub name: String,
    /// 远端可执行文件或应用包绝对路径。
    pub executable_path: String,
    /// 可选分类图标标识（供客户端匹配分类矢量图标）。
    #[uniffi(default = None)]
    pub icon_key: Option<String>,
    /// 可选启动命令行参数列表。
    #[uniffi(default = [])]
    pub args: Vec<String>,
    /// 可选英文原名（如 macOS `en.lproj` `"WeChat"`），供中英文联合检索。
    #[uniffi(default = None)]
    pub english_name: Option<String>,
    /// 当前是否正在远端电脑运行（供 UI 展示「运行中」徽标并置顶）。
    #[uniffi(default = false)]
    pub is_running: bool,
    /// 当前可见顶层窗口标题列表（支持按打开的文档/项目名搜索定位应用）。
    #[uniffi(default = [])]
    pub window_titles: Vec<String>,
}

impl From<InstalledAppDescriptor> for MobileRemoteAppItem {
    /// 从旧版 V1 `InstalledAppDescriptor` 映射为移动端「快速启动」条目。
    fn from(value: InstalledAppDescriptor) -> Self {
        Self {
            name: value.name,
            executable_path: value.executable_path,
            icon_key: value.icon_key,
            args: Vec::new(),
            english_name: None,
            is_running: false,
            window_titles: Vec::new(),
        }
    }
}

impl From<AppCatalogEntryV2> for MobileRemoteAppItem {
    /// 从增强应用目录 V2 `AppCatalogEntryV2` 映射为移动端「快速启动」条目。
    fn from(value: AppCatalogEntryV2) -> Self {
        Self {
            name: value.name,
            executable_path: value.executable_path,
            icon_key: value.icon_key,
            args: Vec::new(),
            english_name: value.english_name,
            is_running: value.is_running,
            window_titles: value.window_titles,
        }
    }
}

/// 按名称、英文原名与窗口标题做大小写不敏感包含匹配过滤远端应用列表，并保持运行中应用稳定置顶。
#[uniffi::export]
pub fn filter_remote_apps_query(
    apps: Vec<MobileRemoteAppItem>,
    query: String,
) -> Vec<MobileRemoteAppItem> {
    let needle = query.trim().to_lowercase();
    let mut filtered: Vec<MobileRemoteAppItem> = apps
        .into_iter()
        .filter(|app| {
            needle.is_empty()
                || app.name.to_lowercase().contains(&needle)
                || app
                    .english_name
                    .as_deref()
                    .is_some_and(|name| name.to_lowercase().contains(&needle))
                || app
                    .window_titles
                    .iter()
                    .any(|title| title.to_lowercase().contains(&needle))
        })
        .collect();
    filtered.sort_by_key(|a| std::cmp::Reverse(a.is_running));
    filtered
}

/// 移动端本地 TCP 端口映射隧道监听状态。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, uniffi::Enum)]
pub enum MobilePortTunnelState {
    #[default]
    Starting,
    Listening,
    Stopped,
    Error,
}

/// 手机本机 `127.0.0.1` 端口可用性检测与智能冲突规避推荐结果。
#[derive(Clone, Debug, Eq, PartialEq, uniffi::Record)]
pub struct MobileLocalPortCheck {
    /// 请求检测的本地端口号。
    pub requested_port: i32,
    /// 当前是否可在手机 `127.0.0.1` 上直接绑定监听。
    pub available: bool,
    /// 推荐使用的可用本地端口号（当 `< 1024` 特权受限或端口被占用时自动给出空闲端口）。
    pub suggested_port: i32,
    /// 不可用时的可读中文原因提示。
    pub reason: Option<String>,
}

/// 单条移动端本地 TCP 端口映射隧道实时快照。
#[derive(Clone, Debug, Eq, PartialEq, uniffi::Record)]
pub struct MobilePortForwardTunnel {
    /// 规则唯一标识（UUID 字符串）。
    pub rule_id: String,
    /// 规则可读名称（如 `"Web 5173"`）。
    pub name: String,
    /// 手机本地监听绑定地址（固定为 `"127.0.0.1"`）。
    pub bind_host: String,
    /// 手机本地监听端口。
    pub local_port: i32,
    /// 远端电脑侧连接的目标主机（默认 `"127.0.0.1"`）。
    pub remote_host: String,
    /// 远端电脑侧连接的目标端口。
    pub remote_port: i32,
    /// 是否启用该转发规则。
    pub enabled: bool,
    /// 当前本地监听运行状态。
    pub state: MobilePortTunnelState,
    /// 当前正在并发转发的活跃 TCP 连接数。
    pub active_connections: i32,
    /// 累计建立的本地入站连接总数。
    pub total_connections: i64,
    /// 累计上行（手机 -> 远端）字节数。
    pub bytes_tx: i64,
    /// 累计下行（远端 -> 手机）字节数。
    pub bytes_rx: i64,
    /// 若识别为常见 Web/HTTP 服务端口，自动填充 `"http://127.0.0.1:<local_port>"` 供一键浏览器打开。
    pub local_url_hint: Option<String>,
    /// 最近一次连接或绑定异常说明。
    pub last_error: Option<String>,
}

/// 移动端本地端口映射状态与实时活跃连接数变更回调接口。
#[uniffi::export(with_foreign)]
pub trait MobilePortForwardListener: Send + Sync {
    /// 隧道列表、监听状态、活跃连接数或错误信息更新时回调。
    fn on_tunnels_updated(&self, tunnels: Vec<MobilePortForwardTunnel>);
}
