//! Plane 3 本地 TCP「端口映射」UniFFI 跨语言契约。
//!
//! @author kongweiguang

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
