//! 「自适应手机比例虚拟屏」状态机与会话侧执行动作：
//! - `AdaptiveDisplayState` 为纯状态机（可宿主单测），统一管理扩展/独占模式、待挂载、虚拟屏 ID、
//!   原物理屏、退出独占反向恢复与重连重挂；
//! - 会话侧负责把状态机给出的 `AdaptiveTopologyAction` 落实为切屏（先 `notify_display_switching`）或重新挂载。
//!
//! @author kongweiguang

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use nndesk_application::AUTO_VIRTUAL_DISPLAY_SLOT;
use nndesk_domain::{DeviceOs, VirtualDisplayMode};
use nndesk_protocol::DisplayDescriptor;

use crate::{
    error::MobileError,
    session::{MobileRemoteSession, controls::compute_adaptive_mobile_virtual_resolution},
};

/// 独占超级屏（`SuperScreenExclusive`）协议约定的固定槽位（主仓仅对 slot 0 启用物理屏屏蔽）。
pub const EXCLUSIVE_VIRTUAL_DISPLAY_SLOT: u8 = 0;

/// 过渡态（等待挂载或等待物理屏恢复）的最大有效时长，超时自动解锁 UI 防止永久卡死。
pub const ADAPTIVE_PENDING_TTL: Duration = Duration::from_secs(10);

/// 一次自适应虚拟屏挂载请求的参数（重连后重挂沿用）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdaptiveDisplayRequest {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    pub exclusive: bool,
}

/// 收到显示器拓扑后应执行的动作。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdaptiveTopologyAction {
    None,
    /// 切换观看到指定显示器（调用方必须先 `notify_display_switching`）。
    SwitchTo(u16),
    /// 虚拟屏在重连/服务接管后已消失，按原参数重新挂载（`seq` 为本次重挂尝试序号，供超时回滚认领）。
    Reattach {
        request: AdaptiveDisplayRequest,
        seq: u64,
    },
    /// 关闭/超时后迟到的在途挂载终于出现：认领并拔除，杜绝孤儿虚拟屏。
    DetachOrphan(u16),
}

/// 自适应虚拟屏纯状态机（支持扩展副屏与 Windows 独占超级屏）。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AdaptiveDisplayState {
    pub enabled: bool,
    pub exclusive: bool,
    pub virtual_display_id: Option<u16>,
    pub pending_attach: bool,
    /// 退出独占模式已发送 `detach` 后，等待物理显示器重新上线并自动切回原物理屏。
    pub pending_restore_physical: bool,
    /// 已发送 `detach` 卸载旧虚拟屏，等待宿主机拓扑确认旧屏彻底消失后再发送新分辨率/新模式的 `attach`。
    pub pending_reattach: Option<AdaptiveDisplayRequest>,
    /// 正在等待卸载确认的旧虚拟屏 ID（仅在 `pending_reattach.is_some()` 时有效）。
    pub detaching_virtual_display_id: Option<u16>,
    /// 两段式重挂前保存的旧独占标志与旧请求，用于异步 `DetachVirtualDisplay` 被拒绝时无损回滚。
    pub reattach_prev_exclusive: bool,
    pub reattach_prev_request: Option<AdaptiveDisplayRequest>,
    /// 过渡态自动解锁截止时间，防止丢拓扑或无头主机导致过渡态永久锁死 UI。
    pub pending_deadline: Option<Instant>,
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

    /// 指定时刻下是否处于等待被控端拓扑确认的过渡态（挂载中、两段式重挂中或退出独占恢复物理屏中）。
    pub fn is_pending_at(&self, now: Instant) -> bool {
        (self.pending_attach || self.pending_restore_physical || self.pending_reattach.is_some())
            && self.pending_deadline.is_none_or(|deadline| now < deadline)
    }

    /// 是否处于等待被控端拓扑确认的过渡态（超过 TTL 自动解锁 UI）。
    pub fn is_pending(&self) -> bool {
        self.is_pending_at(Instant::now())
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
        self.exclusive = request.exclusive;
        self.virtual_display_id = None;
        self.pending_attach = true;
        self.pending_restore_physical = false;
        self.pending_reattach = None;
        self.detaching_virtual_display_id = None;
        self.pending_deadline = Some(Instant::now() + ADAPTIVE_PENDING_TTL);
        self.resync_pending = false;
        self.request = Some(request);
        // 仅记录非虚拟的物理显示器作为恢复目标，避免从扩展虚拟屏切换至独占时误记旧虚拟屏 ID。
        if self.previous_physical_display_id.is_none() {
            let active_is_physical =
                current_active.filter(|id| displays.iter().any(|d| d.id == *id && !d.is_virtual));
            self.previous_physical_display_id = active_is_physical.or_else(|| {
                displays
                    .iter()
                    .find(|d| !d.is_virtual && d.is_primary)
                    .or_else(|| displays.iter().find(|d| !d.is_virtual))
                    .map(|d| d.id)
            });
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

    /// 开始两段式重挂（折叠屏改分辨率或独占↔扩展切换）：
    /// 先发送 `detach(detaching_vid)`，等待拓扑确认 `detaching_vid` 消失后再由 `on_topology` 触发 `Reattach(request)`，
    /// 彻底避免宿主机 `Detach` 与 `Attach` 两个异步任务并发抢锁乱序。
    pub fn begin_reattach(
        &mut self,
        detaching_vid: u16,
        request: AdaptiveDisplayRequest,
        current_active: Option<u16>,
        displays: &[DisplayDescriptor],
    ) {
        let prev_exclusive = self.exclusive;
        let prev_request = self.request;
        self.begin_request(request, current_active, displays);
        self.detaching_virtual_display_id = Some(detaching_vid);
        self.pending_reattach = Some(request);
        self.reattach_prev_exclusive = prev_exclusive;
        self.reattach_prev_request = prev_request;
    }

    /// 处理显示器拓扑更新，返回需要执行的动作。
    ///
    /// 设计原因：
    /// - 退出独占恢复期：等待物理显示器重新上线，优先切回原物理屏（或主物理屏）；
    /// - 独占挂载等待期：要求拓扑中已屏蔽物理屏或出现全新虚拟屏，避免被切换前的旧扩展屏拓扑误判；
    /// - 扩展挂载等待期：优先选“发起请求后新出现”的虚拟屏；
    /// - 重连后若原虚拟屏仍在则重新切过去同步视口，消失则按原参数重挂；稳态下虚拟屏被远端拔掉时清空状态。
    pub fn on_topology(&mut self, displays: &[DisplayDescriptor]) -> AdaptiveTopologyAction {
        if self.pending_restore_physical && !self.enabled {
            let physical: Vec<&DisplayDescriptor> =
                displays.iter().filter(|d| !d.is_virtual).collect();
            if !physical.is_empty() {
                self.pending_restore_physical = false;
                self.pending_deadline = None;
                let preferred = self
                    .previous_physical_display_id
                    .take()
                    .filter(|id| physical.iter().any(|d| d.id == *id));
                let target = preferred.unwrap_or_else(|| {
                    physical
                        .iter()
                        .find(|d| d.is_primary)
                        .copied()
                        .unwrap_or(physical[0])
                        .id
                });
                return AdaptiveTopologyAction::SwitchTo(target);
            }
            // 无头宿主机退出独占后不会出现物理屏：一旦独占虚拟屏已从拓扑移除即结束恢复等待。
            let exclusive_still_present = displays
                .iter()
                .any(|d| d.is_virtual && d.id == u16::from(EXCLUSIVE_VIRTUAL_DISPLAY_SLOT));
            if !exclusive_still_present {
                self.pending_restore_physical = false;
                self.pending_deadline = None;
            }
            return AdaptiveTopologyAction::None;
        }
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
        let has_physical = displays.iter().any(|d| !d.is_virtual);

        // 两段式重挂第一阶段：等待被卸载的旧虚拟屏从拓扑中彻底消失后，再触发新分辨率/新模式的 Attach。
        if let Some(reattach_req) = self.pending_reattach {
            let still_present = self
                .detaching_virtual_display_id
                .is_some_and(|vid| virtual_ids.contains(&vid));
            if still_present {
                return AdaptiveTopologyAction::None;
            }
            self.pending_reattach = None;
            self.detaching_virtual_display_id = None;
            self.known_virtual_ids = virtual_ids;
            self.pending_attach = true;
            self.pending_deadline = Some(Instant::now() + ADAPTIVE_PENDING_TTL);
            return AdaptiveTopologyAction::Reattach(reattach_req);
        }

        if self.pending_attach {
            let fresh = if self.exclusive {
                if virtual_ids.is_empty() {
                    // 独占改分辨率前已先卸载旧独占屏：一旦观察到旧虚拟屏消失，清空旧 ID 集合以放行新独占屏。
                    self.known_virtual_ids.clear();
                    None
                } else if !has_physical {
                    // 独占确认：所有在线显示器均为虚拟屏（物理屏已屏蔽）。
                    // 若本次是独占改分辨率（slot 0 已在 known_virtual_ids 中且尚未观察到卸载清空），
                    // 要求新分辨率已生效，防止被卸载前遗留的旧分辨率拓扑误判。
                    let slot0 = u16::from(EXCLUSIVE_VIRTUAL_DISPLAY_SLOT);
                    let candidate = virtual_ids
                        .iter()
                        .copied()
                        .find(|id| *id == slot0)
                        .or_else(|| virtual_ids.last().copied());
                    candidate.filter(|id| {
                        !self.known_virtual_ids.contains(id)
                            || self.request.is_some_and(|req| {
                                displays.iter().any(|d| {
                                    d.id == *id && d.width == req.width && d.height == req.height
                                })
                            })
                    })
                } else {
                    // 兼容未屏蔽物理屏的场景：仅接受新出现的虚拟屏，不被旧扩展屏误触发。
                    virtual_ids
                        .iter()
                        .rev()
                        .find(|id| !self.known_virtual_ids.contains(id))
                        .copied()
                }
            } else {
                virtual_ids
                    .iter()
                    .rev()
                    .find(|id| !self.known_virtual_ids.contains(id))
                    .copied()
            };
            if let Some(found) = fresh {
                self.virtual_display_id = Some(found);
                self.pending_attach = false;
                self.pending_deadline = None;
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
                    self.pending_deadline = Some(Instant::now() + ADAPTIVE_PENDING_TTL);
                    self.known_virtual_ids = virtual_ids;
                    self.attach_seq = self.attach_seq.wrapping_add(1);
                    AdaptiveTopologyAction::Reattach {
                        request,
                        seq: self.attach_seq,
                    }
                }
                None => {
                    self.enabled = false;
                    self.exclusive = false;
                    self.pending_deadline = None;
                    AdaptiveTopologyAction::None
                }
            };
        }
        // 稳态绝不认领现存虚拟屏（那多半是手动建的）：只在自适应屏
        // 消失时按原参数重挂，新屏仍走 pending 的「新出现」认领。
        // 独占屏消失且物理屏已恢复时，同步清空独占态。
        if let Some(vid) = self.virtual_display_id
            && !virtual_ids.contains(&vid)
        {
            self.virtual_display_id = None;
            if self.exclusive && has_physical {
                self.enabled = false;
                self.exclusive = false;
                self.request = None;
            } else if let Some(request) = self.request {
                self.pending_attach = true;
                self.known_virtual_ids = virtual_ids;
                self.attach_seq = self.attach_seq.wrapping_add(1);
                return AdaptiveTopologyAction::Reattach {
                    request,
                    seq: self.attach_seq,
                };
            } else {
                self.enabled = false;
            }
        }
        AdaptiveTopologyAction::None
    }

    /// 被控端拒绝挂载虚拟屏时回滚；返回是否确实发生了回滚（仅在等待挂载期间生效）。
    pub fn on_attach_rejected(&mut self) -> bool {
        if !self.pending_attach && self.pending_reattach.is_none() {
            return false;
        }
        self.enabled = false;
        self.exclusive = false;
        self.pending_attach = false;
        self.pending_restore_physical = false;
        self.pending_reattach = None;
        self.detaching_virtual_display_id = None;
        self.pending_deadline = None;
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

    /// 被控端拒绝卸载独占虚拟屏时清除恢复等待态，防止过渡态锁死 UI。
    pub fn on_detach_rejected(&mut self) -> bool {
        if self.pending_restore_physical {
            self.pending_restore_physical = false;
            self.pending_deadline = None;
            return true;
        }
        if self.pending_reattach.is_some() {
            let prev_vid = self.detaching_virtual_display_id.take();
            self.pending_reattach = None;
            self.pending_attach = false;
            self.pending_deadline = None;
            self.exclusive = self.reattach_prev_exclusive;
            if self.reattach_prev_request.is_some() {
                self.request = self.reattach_prev_request.take();
            }
            if self.virtual_display_id.is_none() {
                self.virtual_display_id = prev_vid;
            }
            return true;
        }
        false
    }

    /// 重连或服务接管成功后调用：旧连接上的在途挂载已作废，下次拓扑结算时统一重新切换或重挂自适应视口。
    pub fn arm_resync(&mut self) {
        if self.enabled {
            self.pending_attach = false;
            self.pending_reattach = None;
            self.detaching_virtual_display_id = None;
            self.pending_deadline = None;
            self.resync_pending = true;
        }
    }

    /// 退出独占模式且 `detach_virtual_display` 成功后调用：
    /// 保留 `previous_physical_display_id` 并进入等待物理拓扑恢复态，待物理屏上线后自动切回。
    pub fn mark_exclusive_detached_for_restore(&mut self) {
        self.enabled = false;
        self.exclusive = false;
        self.pending_attach = false;
        self.pending_reattach = None;
        self.detaching_virtual_display_id = None;
        self.resync_pending = false;
        self.request = None;
        self.virtual_display_id = None;
        self.known_virtual_ids.clear();
        self.pending_restore_physical = true;
        self.pending_deadline = Some(Instant::now() + ADAPTIVE_PENDING_TTL);
    }

    /// 关闭自适应（扩展模式或断开会话清理），返回 `(待拔除虚拟屏, 待切回原物理屏)`。
    pub fn disable(&mut self) -> (Option<u16>, Option<u16>) {
        if self.pending_attach
            && let Some(request) = self.request
        {
            self.cancelled_attach = Some((self.known_virtual_ids.clone(), request));
        }
        let vid = self
            .virtual_display_id
            .take()
            .or_else(|| self.detaching_virtual_display_id.take())
            .or_else(|| {
                (self.enabled && self.exclusive)
                    .then_some(u16::from(EXCLUSIVE_VIRTUAL_DISPLAY_SLOT))
            });
        self.enabled = false;
        self.exclusive = false;
        self.pending_attach = false;
        self.pending_restore_physical = false;
        self.pending_reattach = None;
        self.pending_deadline = None;
        self.resync_pending = false;
        self.request = None;
        self.known_virtual_ids.clear();
        (vid, self.previous_physical_display_id.take())
    }

    /// 手动移除的虚拟屏恰好是自适应屏时同步关闭自适应状态；若为独占屏则转入物理屏恢复等待。
    pub fn forget_if_matches(&mut self, display_id: u16) {
        let matches_active = self.virtual_display_id == Some(display_id)
            || (self.enabled
                && self.exclusive
                && self.virtual_display_id.is_none()
                && display_id == u16::from(EXCLUSIVE_VIRTUAL_DISPLAY_SLOT));
        if matches_active {
            if self.exclusive {
                self.mark_exclusive_detached_for_restore();
            } else {
                self.enabled = false;
                self.exclusive = false;
                self.pending_attach = false;
                self.pending_deadline = None;
                self.virtual_display_id = None;
                self.resync_pending = false;
                self.request = None;
            }
        }
    }
}

impl MobileRemoteSession {
    /// 一键开关自适应虚拟屏（支持扩展副屏与 Windows 独占超级屏）的内部实现。
    pub(crate) async fn apply_adaptive_display_inner(
        self: &Arc<Self>,
        enabled: bool,
        exclusive: bool,
        phone_width_px: i32,
        phone_height_px: i32,
        refresh_hz: i32,
    ) -> Result<(), MobileError> {
        // 开启须全控且非观看模式（对齐 Android canMutate）；关闭/还原
        // 只要求已授予全控，观看模式下也必须能关掉（见 ensure 注释）。
        if enabled {
            self.ensure_remote_mutation_permitted("开启自适应手机屏幕比例虚拟屏")?;
            let snap = self.orchestrator.snapshot();
            if exclusive {
                if snap.remote_os != Some(DeviceOs::Windows) {
                    return Err(MobileError::Unsupported {
                        reason: "当前仅 Windows 被控端支持独占虚拟屏模式（关闭物理显示器）"
                            .to_owned(),
                    });
                }
                let supports_vdd = snap
                    .remote_capabilities
                    .as_ref()
                    .is_some_and(|c| c.supports_virtual_display);
                if !supports_vdd {
                    return Err(MobileError::Unsupported {
                        reason: "被控端未启用虚拟显示器驱动，暂不支持独占虚拟屏".to_owned(),
                    });
                }
            }

            let (width, height) =
                compute_adaptive_mobile_virtual_resolution(phone_width_px, phone_height_px);
            let request = AdaptiveDisplayRequest {
                width,
                height,
                refresh_hz: refresh_hz.clamp(30, 120) as u32,
                exclusive,
            };

            let already_active_same_request = self.with_adaptive(|state| {
                state.enabled
                    && state.exclusive == exclusive
                    && state.virtual_display_id.is_some()
                    && !state.pending_attach
                    && !state.pending_restore_physical
                    && state.pending_reattach.is_none()
                    && state.request == Some(request)
            });
            if already_active_same_request {
                return Ok(());
            }

            // 若已在两段式重挂等待卸载中（如折叠屏连续快速开合），直接更新目标参数，等旧屏卸载完直接按最新目标重挂。
            let updated_inflight_reattach = self.with_adaptive(|state| {
                if state.pending_reattach.is_some() {
                    state.exclusive = exclusive;
                    state.request = Some(request);
                    state.pending_reattach = Some(request);
                    state.pending_deadline = Some(Instant::now() + ADAPTIVE_PENDING_TTL);
                    true
                } else {
                    false
                }
            });
            if updated_inflight_reattach {
                self.emit_snapshot_changed();
                return Ok(());
            }

            // 若当前已有活跃虚拟屏（折叠屏改分辨率或独占↔扩展切换），严格走两段式：
            // 仅发送 `detach_virtual_display`，待宿主机广播新拓扑确认旧屏彻底消失后，
            // 再由 `on_topology` 返回 `Reattach(request)` 发送 `AttachVirtualDisplay`，彻底避免宿主机抢锁乱序。
            let prev_vid_to_detach = self.with_adaptive(|state| {
                if state.enabled && state.exclusive {
                    Some(
                        state
                            .virtual_display_id
                            .unwrap_or(u16::from(EXCLUSIVE_VIRTUAL_DISPLAY_SLOT)),
                    )
                } else if state.enabled && !state.exclusive {
                    state.virtual_display_id
                } else {
                    None
                }
            });
            if let Some(vid) = prev_vid_to_detach {
                // 必须在 await detach 之前武装 begin_reattach，避免快局域网下宿主机提前回传新拓扑造成丢唤醒。
                let prev_state = self.with_adaptive(|state| {
                    let snapshot = state.clone();
                    state.begin_reattach(vid, request, snap.active_display_id, &snap.displays);
                    snapshot
                });
                self.emit_snapshot_changed();
                if let Err(err) = self.orchestrator.detach_virtual_display(vid).await {
                    self.with_adaptive(|state| *state = prev_state);
                    self.emit_snapshot_changed();
                    return Err(err.into());
                }
                return Ok(());
            }

            let seq = self.with_adaptive(|state| {
                state.begin_request(request, snap.active_display_id, &snap.displays)
            });
            self.emit_snapshot_changed();
            if let Err(err) = self.send_adaptive_attach(request).await {
                if prev_exclusive_vid.is_some() {
                    self.with_adaptive(AdaptiveDisplayState::mark_exclusive_detached_for_restore);
                } else {
                    self.with_adaptive(|state| state.on_attach_timeout(seq));
                }
                self.emit_snapshot_changed();
                return Err(err);
            }
            self.spawn_adaptive_attach_timeout(seq);
        } else {
            let already_detaching = self.with_adaptive(|state| {
                if state.pending_reattach.is_some() {
                    let was_exclusive = state.exclusive
                        || state.detaching_virtual_display_id
                            == Some(u16::from(EXCLUSIVE_VIRTUAL_DISPLAY_SLOT));
                    if was_exclusive {
                        state.mark_exclusive_detached_for_restore();
                    } else {
                        let _ = state.disable();
                    }
                    true
                } else {
                    false
                }
            });
            if already_detaching {
                self.emit_snapshot_changed();
                return Ok(());
            }
            let exclusive_detach_vid = self.with_adaptive(|state| {
                if state.exclusive {
                    Some(
                        state
                            .virtual_display_id
                            .unwrap_or(u16::from(EXCLUSIVE_VIRTUAL_DISPLAY_SLOT)),
                    )
                } else {
                    None
                }
            });
            if let Some(vid) = exclusive_detach_vid {
                // 独占模式退出必须采用反向顺序：先 detach 等待物理屏拓扑恢复后再自动切回，
                // 绝不向离线物理屏发送 switch_display；若 detach 失败则保留状态允许用户重试。
                self.orchestrator.detach_virtual_display(vid).await?;
                self.with_adaptive(AdaptiveDisplayState::mark_exclusive_detached_for_restore);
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
                self.emit_snapshot_changed();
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
            if (state.resync_pending || state.pending_restore_physical) && !displays.is_empty() {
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

    /// 按扩展/独占模式发送挂载请求：扩展用自动槽位允许并存，独占固定使用 `slot = 0`。
    async fn send_adaptive_attach(
        &self,
        request: AdaptiveDisplayRequest,
    ) -> Result<(), MobileError> {
        let (slot, mode) = if request.exclusive {
            (
                EXCLUSIVE_VIRTUAL_DISPLAY_SLOT,
                VirtualDisplayMode::SuperScreenExclusive,
            )
        } else {
            (AUTO_VIRTUAL_DISPLAY_SLOT, VirtualDisplayMode::Extend)
        };
        self.orchestrator
            .attach_virtual_display(
                slot,
                request.width,
                request.height,
                request.refresh_hz,
                mode,
            )
            .await?;
        Ok(())
    }
}
