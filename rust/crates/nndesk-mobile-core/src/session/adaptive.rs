//! 「自适应手机比例虚拟屏」状态机与会话侧执行动作：
//! - `AdaptiveDisplayState` 为纯状态机（可宿主单测），统一管理开关、待挂载、虚拟屏 ID、原物理屏与重连重挂；
//! - 会话侧负责把状态机给出的 `AdaptiveTopologyAction` 落实为切屏（先 `notify_display_switching`）或重新挂载。
//!
//! @author kongweiguang

use std::{sync::Arc, time::Duration};

use nndesk_application::AUTO_VIRTUAL_DISPLAY_SLOT;
use nndesk_domain::VirtualDisplayMode;
use nndesk_protocol::DisplayDescriptor;

use crate::{
    error::MobileError,
    session::{MobileRemoteSession, controls::compute_adaptive_mobile_virtual_resolution},
};

/// 一次自适应虚拟屏挂载请求的参数（重连后重挂沿用）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdaptiveDisplayRequest {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
}

/// 收到显示器拓扑后应执行的动作。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdaptiveTopologyAction {
    None,
    /// 切换观看到该虚拟屏（调用方必须先 `notify_display_switching`）。
    SwitchTo(u16),
    /// 虚拟屏在重连/服务接管后已消失，按原参数重新挂载（`seq` 为本次重挂尝试序号，供超时回滚认领）。
    Reattach {
        request: AdaptiveDisplayRequest,
        seq: u64,
    },
    /// 关闭/超时后迟到的在途挂载终于出现：认领并拔除，杜绝孤儿虚拟屏。
    DetachOrphan(u16),
}

/// 自适应虚拟屏纯状态机。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AdaptiveDisplayState {
    pub enabled: bool,
    pub virtual_display_id: Option<u16>,
    pub pending_attach: bool,
    pub resync_pending: bool,
    pub request: Option<AdaptiveDisplayRequest>,
    pub previous_physical_display_id: Option<u16>,
    /// 发起挂载时已存在的虚拟屏 ID，用于在多块虚拟屏中精确识别新建的那块。
    pub known_virtual_ids: Vec<u16>,
    /// 挂载尝试单调序号：每次发起挂载/重挂递增，超时回滚只认领自己那一次尝试，
    /// 避免旧尝试的超时定时器误杀用户关开后新发起的同参数挂载。
    pub attach_seq: u64,
    /// 关闭/超时时在途挂载的认领凭据 `(发起时已知虚拟屏, 请求尺寸)`；
    /// 迟到拓扑中尺寸吻合的新虚拟屏即孤儿，拔除后清空。
    pub cancelled_attach: Option<(Vec<u16>, AdaptiveDisplayRequest)>,
}

/// 自适应虚拟屏挂载等待上限。被控端挂载本身有界（OS 操作 6s 超时 + DXGI 轮询约 1.5s×2），
/// 正常回执（拓扑或拒绝 ack）远在此限内到达；超时仍在 `pending_attach` 说明回执已丢失或
/// 被控端挂载任务卡死，必须回滚开关并告知用户，绝不能让开关永久呈「开」却无虚拟屏。
pub const ADAPTIVE_ATTACH_TIMEOUT: Duration = Duration::from_secs(15);

impl AdaptiveDisplayState {
    /// 以连接时的活跃显示器初始化（只记录原物理屏，不开启自适应）。
    pub fn with_previous_display(previous: Option<u16>) -> Self {
        Self {
            previous_physical_display_id: previous,
            ..Self::default()
        }
    }

    /// 开始一次挂载请求：记录参数、原物理屏与已存在虚拟屏，等待拓扑回报新屏。
    /// 返回本次尝试序号，供调用方挂超时回滚定时器精确认领。
    pub fn begin_request(
        &mut self,
        request: AdaptiveDisplayRequest,
        current_active: Option<u16>,
        displays: &[DisplayDescriptor],
    ) -> u64 {
        self.enabled = true;
        self.pending_attach = true;
        self.resync_pending = false;
        self.request = Some(request);
        if self.previous_physical_display_id.is_none() {
            self.previous_physical_display_id = current_active;
        }
        self.known_virtual_ids = displays
            .iter()
            .filter(|d| d.is_virtual)
            .map(|d| d.id)
            .collect();
        self.cancelled_attach = None;
        self.attach_seq = self.attach_seq.wrapping_add(1);
        self.attach_seq
    }

    /// 处理显示器拓扑更新，返回需要执行的动作。
    ///
    /// 设计原因：挂载等待期优先选“发起请求后新出现”的虚拟屏，避免多块虚拟屏时误切到手动建的那块；
    /// 重连后若原虚拟屏仍在则重新切过去同步视口，消失则按原参数重挂；稳态下虚拟屏被远端拔掉时清空 ID。
    pub fn on_topology(&mut self, displays: &[DisplayDescriptor]) -> AdaptiveTopologyAction {
        if !self.enabled {
            if let Some((known, request)) = &self.cancelled_attach {
                let orphan = displays
                    .iter()
                    .rev()
                    .find(|d| {
                        d.is_virtual
                            && !known.contains(&d.id)
                            && d.width == request.width
                            && d.height == request.height
                    })
                    .map(|d| d.id);
                if let Some(id) = orphan {
                    self.cancelled_attach = None;
                    return AdaptiveTopologyAction::DetachOrphan(id);
                }
            }
            return AdaptiveTopologyAction::None;
        }
        let virtual_ids: Vec<u16> = displays
            .iter()
            .filter(|d| d.is_virtual)
            .map(|d| d.id)
            .collect();
        if self.pending_attach {
            // 只认领发起请求后新出现的虚拟屏：挂载完成前到达的中间拓扑里若只有先前已存在的
            // 虚拟屏，绝不能误切过去并清掉 pending——那样真正的自适应屏随后出现时稳态分支
            // 不再切屏，且被控端拒绝 ack 到达时 pending 已清、回滚失效，开关会假「开」。
            // AUTO 槽位由被控端挑空闲槽新建，拓扑内 ID 唯一，新屏 ID 必然不在 known 集合中。
            let fresh = virtual_ids
                .iter()
                .rev()
                .find(|id| !self.known_virtual_ids.contains(id))
                .copied();
            if let Some(found) = fresh {
                self.virtual_display_id = Some(found);
                self.pending_attach = false;
                self.resync_pending = false;
                return AdaptiveTopologyAction::SwitchTo(found);
            }
            return AdaptiveTopologyAction::None;
        }
        if self.resync_pending {
            self.resync_pending = false;
            if let Some(vid) = self.virtual_display_id
                && virtual_ids.contains(&vid)
            {
                return AdaptiveTopologyAction::SwitchTo(vid);
            }
            self.virtual_display_id = None;
            return match self.request {
                Some(request) => {
                    self.pending_attach = true;
                    self.known_virtual_ids = virtual_ids;
                    self.attach_seq = self.attach_seq.wrapping_add(1);
                    AdaptiveTopologyAction::Reattach {
                        request,
                        seq: self.attach_seq,
                    }
                }
                None => {
                    self.enabled = false;
                    AdaptiveTopologyAction::None
                }
            };
        }
        // 稳态绝不认领现存虚拟屏（那多半是手动建的）：只在自适应屏
        // 消失时按原参数重挂，新屏仍走 pending 的「新出现」认领。
        if let Some(vid) = self.virtual_display_id
            && !virtual_ids.contains(&vid)
        {
            self.virtual_display_id = None;
            if let Some(request) = self.request {
                self.pending_attach = true;
                self.known_virtual_ids = virtual_ids;
                self.attach_seq = self.attach_seq.wrapping_add(1);
                return AdaptiveTopologyAction::Reattach {
                    request,
                    seq: self.attach_seq,
                };
            }
            self.enabled = false;
        }
        AdaptiveTopologyAction::None
    }

    /// 被控端拒绝挂载虚拟屏时回滚；返回是否确实发生了回滚（仅在等待挂载期间生效）。
    pub fn on_attach_rejected(&mut self) -> bool {
        if !self.pending_attach {
            return false;
        }
        self.enabled = false;
        self.pending_attach = false;
        self.resync_pending = false;
        self.request = None;
        self.known_virtual_ids.clear();
        true
    }

    /// 挂载超时回滚：仅当仍在等待同一次尝试（序号未被新尝试取代）时才回滚，
    /// 返回是否确实发生了回滚。已切到新屏、已被拒绝或用户已关开的尝试不受旧定时器影响。
    pub fn on_attach_timeout(&mut self, seq: u64) -> bool {
        if !self.pending_attach || self.attach_seq != seq {
            return false;
        }
        // 超时不等于没挂上：留认领凭据，迟到出现的屏按孤儿拔除。
        if let Some(request) = self.request {
            self.cancelled_attach = Some((self.known_virtual_ids.clone(), request));
        }
        self.on_attach_rejected()
    }

    /// 重连或服务接管成功后调用：旧连接上的在途挂载已作废，下次拓扑结算时统一重新切换或重挂自适应视口。
    pub fn arm_resync(&mut self) {
        if self.enabled {
            self.pending_attach = false;
            self.resync_pending = true;
        }
    }

    /// 关闭自适应，返回 `(待拔除虚拟屏, 待切回原物理屏)`。
    pub fn disable(&mut self) -> (Option<u16>, Option<u16>) {
        if self.pending_attach
            && let Some(request) = self.request
        {
            self.cancelled_attach = Some((self.known_virtual_ids.clone(), request));
        }
        self.enabled = false;
        self.pending_attach = false;
        self.resync_pending = false;
        self.request = None;
        self.known_virtual_ids.clear();
        (
            self.virtual_display_id.take(),
            self.previous_physical_display_id.take(),
        )
    }

    /// 手动移除的虚拟屏恰好是自适应屏时同步关闭自适应状态。
    pub fn forget_if_matches(&mut self, display_id: u16) {
        if self.virtual_display_id == Some(display_id) {
            self.enabled = false;
            self.virtual_display_id = None;
            self.resync_pending = false;
            self.request = None;
        }
    }
}

impl MobileRemoteSession {
    /// 一键开关自适应虚拟屏的内部实现。
    pub(crate) async fn apply_adaptive_display_inner(
        self: &Arc<Self>,
        enabled: bool,
        phone_width_px: i32,
        phone_height_px: i32,
        refresh_hz: i32,
    ) -> Result<(), MobileError> {
        // 开启须全控且非观看模式（对齐 Android canMutate）；关闭/还原
        // 只要求已授予全控，观看模式下也必须能关掉（见 ensure 注释）。
        if enabled {
            self.ensure_remote_mutation_permitted("开启自适应手机屏幕比例虚拟屏")?;
            let (width, height) =
                compute_adaptive_mobile_virtual_resolution(phone_width_px, phone_height_px);
            let request = AdaptiveDisplayRequest {
                width,
                height,
                refresh_hz: refresh_hz.clamp(30, 120) as u32,
            };
            let snap = self.orchestrator.snapshot();
            let seq = self.with_adaptive(|state| {
                state.begin_request(request, snap.active_display_id, &snap.displays)
            });
            if let Err(err) = self.send_adaptive_attach(request).await {
                self.with_adaptive(|state| state.on_attach_timeout(seq));
                self.emit_snapshot_changed();
                return Err(err);
            }
            self.spawn_adaptive_attach_timeout(seq);
        } else {
            let (maybe_vid, maybe_prev) = self.with_adaptive(AdaptiveDisplayState::disable);
            if let Some(prev) = maybe_prev {
                self.media_engine.notify_display_switching();
                let _ = self.orchestrator.switch_display(prev).await;
            }
            if let Some(vid) = maybe_vid {
                let _ = self.orchestrator.detach_virtual_display(vid).await;
            }
        }
        self.emit_snapshot_changed();
        Ok(())
    }

    /// 执行状态机给出的拓扑动作；切屏前必须先让解码器进入等待新流 IDR 状态。
    pub(crate) async fn run_adaptive_topology_action(
        self: &Arc<Self>,
        action: AdaptiveTopologyAction,
    ) {
        match action {
            AdaptiveTopologyAction::None => {}
            AdaptiveTopologyAction::SwitchTo(vid) => {
                self.media_engine.notify_display_switching();
                let _ = self.orchestrator.switch_display(vid).await;
            }
            AdaptiveTopologyAction::DetachOrphan(vid) => {
                let _ = self.orchestrator.detach_virtual_display(vid).await;
            }
            AdaptiveTopologyAction::Reattach { request, seq } => {
                if self.send_adaptive_attach(request).await.is_err() {
                    self.with_adaptive(|state| state.on_attach_timeout(seq));
                    self.emit_snapshot_changed();
                } else {
                    self.spawn_adaptive_attach_timeout(seq);
                }
            }
        }
    }

    /// 为一次挂载尝试挂超时回滚定时器：上限内未收到拓扑切屏或拒绝 ack 时回滚开关并提示，
    /// 杜绝回执丢失/被控端挂载卡死时开关永久假「开」。弱引用不延长会话生命周期。
    fn spawn_adaptive_attach_timeout(self: &Arc<Self>, seq: u64) {
        let weak = Arc::downgrade(self);
        self.runtime.tokio_rt.handle().spawn(async move {
            tokio::time::sleep(ADAPTIVE_ATTACH_TIMEOUT).await;
            let Some(session) = weak.upgrade() else {
                return;
            };
            if session.with_adaptive(|state| state.on_attach_timeout(seq)) {
                session.emit_snapshot_changed();
                session.listener.on_system_control_ack(
                    "VirtualDisplay".to_owned(),
                    false,
                    Some(
                        "自适应虚拟屏挂载超时，未收到被控端确认，请确认被控端虚拟屏驱动正常后重试"
                            .to_owned(),
                    ),
                );
            }
        });
    }

    /// 重连或服务接管成功后：先用重连快照里的拓扑立即同步，拓扑尚未到达时留给控制泵处理。
    pub(crate) async fn resync_adaptive_after_reconnect(
        self: &Arc<Self>,
        displays: &[DisplayDescriptor],
    ) {
        let action = self.with_adaptive(|state| {
            state.arm_resync();
            if state.resync_pending && !displays.is_empty() {
                state.on_topology(displays)
            } else {
                AdaptiveTopologyAction::None
            }
        });
        self.run_adaptive_topology_action(action).await;
    }

    /// 在镜像状态锁内操作自适应状态机（闭包内禁止跨 await 与回调宿主）。
    pub(crate) fn with_adaptive<R>(&self, f: impl FnOnce(&mut AdaptiveDisplayState) -> R) -> R {
        let mut guard = self.mirror.lock().unwrap_or_else(|p| p.into_inner());
        f(&mut guard.adaptive)
    }

    /// 以自动槽位发送挂载请求，允许与手动新建的虚拟屏并存。
    async fn send_adaptive_attach(
        &self,
        request: AdaptiveDisplayRequest,
    ) -> Result<(), MobileError> {
        self.orchestrator
            .attach_virtual_display(
                AUTO_VIRTUAL_DISPLAY_SLOT,
                request.width,
                request.height,
                request.refresh_hz,
                VirtualDisplayMode::Extend,
            )
            .await?;
        Ok(())
    }
}
