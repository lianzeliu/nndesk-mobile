//! Plane 0 控制面扩展能力协调器（`ControlRpcHub`）：
//! 在活跃会话控制泵与免视频轻量连接保活泵中统一记录对端 `PeerCapabilitiesExt`，
//! 供视口自适应与光标呈现等连接必需能力门禁查询。
//!
//! @author kongweiguang

use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use nndesk_protocol::{
    FEAT_CURSOR_PRESENTATION, FEAT_MOBILE_VIEWPORT_FIT, FEAT_OOB_P2P_UPGRADE, FEAT_TRAVERSAL_V2,
    PeerCapabilitiesExtInfo,
};
use tokio::sync::Notify;

/// 返回移动端主控节点对外宣告的扩展能力集合（仅连接必需的视口自适应与光标呈现）。
pub fn mobile_viewer_capabilities_ext() -> PeerCapabilitiesExtInfo {
    PeerCapabilitiesExtInfo {
        feature_bits: FEAT_MOBILE_VIEWPORT_FIT | FEAT_CURSOR_PRESENTATION | FEAT_OOB_P2P_UPGRADE
            | FEAT_TRAVERSAL_V2,
        hw_encode: false,
        capture_backend: String::new(),
    }
}

/// 目标被控端已知的协议扩展能力层级（跨轻量重连与活跃会话共享，避免对 `<= v0.1.10` 主机重复触发未知帧断连）。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum PeerProtocolTier {
    /// 尚未确认对端协议层级（轻量连接首次按需探测前）。
    #[default]
    Unknown,
    /// 已确认对端支持 v3 `PeerCapabilitiesExt` 扩展握手。
    ConfirmedV3(PeerCapabilitiesExtInfo),
    /// 已确认对端为不识别 v3 控制帧的存量旧版（`<= v0.1.10`）主机，严禁再发送任何 v3 消息。
    ConfirmedLegacyV1,
}

/// 附着于单条 `PeerTransport`（活跃远控会话或轻量工具连接）的对端扩展能力记录中心。
#[derive(Default)]
pub struct ControlRpcHub {
    closed: AtomicBool,
    peer_ext: Mutex<Option<PeerCapabilitiesExtInfo>>,
    peer_ext_notify: Notify,
}

impl ControlRpcHub {
    /// 创建空的扩展能力记录中心。
    pub fn new() -> Self {
        Self::default()
    }

    /// 判断绑定连接是否已被控制接收泵标记为关闭。
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// 在同一 `MobileRemoteSession` 跨代次自动重连或 `HostServiceTakeover` 服务接管建立新连接后复位状态：
    /// 清除旧连接断开时锁定的 `closed = true` 与上一代连接残留的 `peer_ext`，
    /// 确保新连接收到 `PeerCapabilitiesExt` 时正常回发本端扩展能力，且不误读旧连接的能力快照。
    pub fn reset_for_reconnect(&self) {
        self.closed.store(false, Ordering::Release);
        *self.peer_ext.lock().unwrap_or_else(|p| p.into_inner()) = None;
        self.peer_ext_notify.notify_waiters();
    }

    /// 记录被控端上报的 `PeerCapabilitiesExt` 并立即唤醒等待扩展能力握手的协程。
    pub fn on_peer_capabilities_ext(&self, ext: PeerCapabilitiesExtInfo) {
        *self.peer_ext.lock().unwrap_or_else(|p| p.into_inner()) = Some(ext);
        self.peer_ext_notify.notify_waiters();
    }

    /// 读取被控端已上报的 `PeerCapabilitiesExt`（未上报的旧版对端返回 `None`）。
    pub fn remote_capabilities_ext(&self) -> Option<PeerCapabilitiesExtInfo> {
        self.peer_ext
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// 在刚完成 `NegotiateStream` 或发起轻量扩展探测的窗口内有界等待对端 `PeerCapabilitiesExt` 到达；
    /// 若对端（如 `<= v0.1.10` 主机）在收到探测帧后直接关闭连接，`fail_all` 会立即唤醒本等待而无需卡满超时。
    pub async fn wait_peer_capabilities_ext(
        &self,
        max_wait: Duration,
    ) -> Option<PeerCapabilitiesExtInfo> {
        if let Some(existing) = self.remote_capabilities_ext() {
            return Some(existing);
        }
        if self.is_closed() {
            return None;
        }
        let notified = self.peer_ext_notify.notified();
        if let Some(existing) = self.remote_capabilities_ext() {
            return Some(existing);
        }
        if self.is_closed() {
            return None;
        }
        let _ = tokio::time::timeout(max_wait, notified).await;
        self.remote_capabilities_ext()
    }

    /// 当底层连接断开时标记关闭并唤醒全部扩展能力等待者，防止无意义卡等超时。
    pub fn fail_all(&self, _reason: &str) {
        self.closed.store(true, Ordering::Release);
        self.peer_ext_notify.notify_waiters();
    }
}
