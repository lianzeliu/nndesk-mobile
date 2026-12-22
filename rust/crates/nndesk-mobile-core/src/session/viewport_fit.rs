//! 原物理屏免驱动「单窗就地自适应」（`MobileViewportFitRequest` / `MobileViewportFitAck`）状态机与会话动作：
//! - 在 macOS 与未安装虚拟显示器驱动的 Windows 主机上均 100% 可用；
//! - 支持一键开关窗口比例适配、`A- / 100% / A+` 远端字号缩放步进（`delta == 0` 自动归零回 `100%`）、
//!   一键强制还原全部远端窗口（`restore_all_remote_windows`），以及重连后自动恢复与断开自动还原闭环。
//!
//! @author kongweiguang

use std::{sync::Arc, time::Duration};

use nndesk_protocol::{FEAT_MOBILE_VIEWPORT_FIT, MobileViewportFitParams, PeerCapabilitiesExtInfo};

use crate::{error::MobileError, session::MobileRemoteSession, types::is_full_control};

/// 纯函数校验会话授权与对端 v3 `FEAT_MOBILE_VIEWPORT_FIT` 特性位（供会话动作与回归单测同源调用）：
/// - `ViewOnly` 会话返回 `MobileError::PermissionDenied`；
/// - 未上报 `PeerCapabilitiesExt` 的存量 `<= v0.1.10` 主机或未置位 `FEAT_MOBILE_VIEWPORT_FIT` 的主机
///   严格返回 `MobileError::Unsupported`，从源头阻断下发未知控制帧导致 Plane 0 闪断。
pub fn validate_window_fit_access_and_capability(
    full_control: bool,
    peer_ext: Option<&PeerCapabilitiesExtInfo>,
) -> Result<(), MobileError> {
    if !full_control {
        return Err(MobileError::PermissionDenied {
            reason: "当前远控会话处于只读观看授权，无法调整被控端窗口几何与字号缩放".to_owned(),
        });
    }
    if !peer_ext.is_some_and(|ext| ext.supports(FEAT_MOBILE_VIEWPORT_FIT)) {
        return Err(MobileError::Unsupported {
            reason: "远端电脑版本较旧或未启用单窗就地自适应，请将远端被控端升级至新版后使用"
                .to_owned(),
        });
    }
    Ok(())
}

/// 单会话持有的「单窗就地自适应」纯状态机（可独立在宿主单测中验证边界与步进逻辑）。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MobileWindowFitState {
    pub enabled: bool,
    pub active: bool,
    pub user_overridden: bool,
    pub detail: Option<String>,
    pub canvas_width_pt: u32,
    pub canvas_height_pt: u32,
    pub device_pixel_ratio_x100: u16,
    pub is_tablet: bool,
    pub font_zoom_steps: i32,
    /// 开启请求序号与是否在等 ack：拒绝/超时只回滚自己那一次开启。
    pub ack_seq: u64,
    pub awaiting_ack: bool,
}

impl Default for MobileWindowFitState {
    fn default() -> Self {
        Self {
            enabled: false,
            active: false,
            user_overridden: false,
            detail: None,
            canvas_width_pt: 844,
            canvas_height_pt: 390,
            device_pixel_ratio_x100: 200,
            is_tablet: false,
            font_zoom_steps: 0,
            ack_seq: 0,
            awaiting_ack: false,
        }
    }
}

impl MobileWindowFitState {
    /// 更新单窗就地自适应开关与手机画布几何参数，生成待发送的协议请求值对象。
    pub fn apply_toggle(
        &mut self,
        enabled: bool,
        canvas_width_pt: i32,
        canvas_height_pt: i32,
        device_pixel_ratio_x100: i32,
        is_tablet: bool,
    ) -> MobileViewportFitParams {
        self.enabled = enabled;
        self.canvas_width_pt = canvas_width_pt.clamp(240, 7680) as u32;
        self.canvas_height_pt = canvas_height_pt.clamp(240, 7680) as u32;
        self.device_pixel_ratio_x100 = device_pixel_ratio_x100.clamp(100, 500) as u16;
        self.is_tablet = is_tablet;
        if enabled {
            self.user_overridden = false;
            self.detail = None;
            self.ack_seq = self.ack_seq.wrapping_add(1);
            self.awaiting_ack = true;
        } else {
            self.active = false;
            self.awaiting_ack = false;
        }
        MobileViewportFitParams {
            enabled,
            canvas_width_pt: self.canvas_width_pt,
            canvas_height_pt: self.canvas_height_pt,
            device_pixel_ratio_x100: self.device_pixel_ratio_x100,
            is_tablet,
            font_zoom_delta: 0,
            force_restore_all: false,
        }
    }

    /// 计算远端字号缩放步进请求：
    /// - `delta > 0`（`A+`）或 `delta < 0`（`A-`）在 `[-8, 12]` 安全界内累加步数；
    /// - `delta == 0`（点击 `100%` 按钮）自动发送反向差值 `-font_zoom_steps` 将远端字号精确归零还原。
    pub fn apply_font_zoom_delta(&mut self, delta: i32) -> MobileViewportFitParams {
        let effective_delta = if delta == 0 {
            let undo = (-self.font_zoom_steps).clamp(-16, 16) as i8;
            self.font_zoom_steps = 0;
            undo
        } else {
            let step = delta.clamp(-8, 8);
            let next = (self.font_zoom_steps + step).clamp(-8, 12);
            let applied = (next - self.font_zoom_steps) as i8;
            self.font_zoom_steps = next;
            applied
        };
        MobileViewportFitParams {
            enabled: self.enabled,
            canvas_width_pt: self.canvas_width_pt,
            canvas_height_pt: self.canvas_height_pt,
            device_pixel_ratio_x100: self.device_pixel_ratio_x100,
            is_tablet: self.is_tablet,
            font_zoom_delta: effective_delta,
            force_restore_all: false,
        }
    }

    /// 一键强制还原全部被控端已调整窗口并清空字号步数。
    pub fn apply_force_restore_all(&mut self) -> MobileViewportFitParams {
        self.enabled = false;
        self.active = false;
        self.user_overridden = false;
        self.detail = None;
        self.font_zoom_steps = 0;
        self.awaiting_ack = false;
        MobileViewportFitParams {
            enabled: false,
            canvas_width_pt: self.canvas_width_pt,
            canvas_height_pt: self.canvas_height_pt,
            device_pixel_ratio_x100: self.device_pixel_ratio_x100,
            is_tablet: self.is_tablet,
            font_zoom_delta: 0,
            force_restore_all: true,
        }
    }

    /// 吸收被控端回传的 `MobileViewportFitAck`（若宿主机前有人手动拖拽窗口则标记 `user_overridden = true`）。
    /// 返回是否发生了拒绝回滚（开启被拒：`active=false` 且非手动覆盖）。
    pub fn on_ack(&mut self, active: bool, user_overridden: bool, detail: Option<String>) -> bool {
        self.awaiting_ack = false;
        self.active = active;
        self.user_overridden = user_overridden;
        self.detail = detail;
        if self.enabled && !active && !user_overridden {
            self.enabled = false;
            if self.detail.as_deref().is_none_or(|d| d.trim().is_empty()) {
                self.detail = Some("单窗就地自适应开启失败，被控端未确认".to_owned());
            }
            return true;
        }
        false
    }

    /// ack 超时回滚：仅认领仍在等待的同一次开启。
    pub fn on_ack_timeout(&mut self, seq: u64) -> bool {
        if !self.awaiting_ack || self.ack_seq != seq || !self.enabled {
            return false;
        }
        self.awaiting_ack = false;
        self.enabled = false;
        self.active = false;
        self.detail = Some("单窗就地自适应开启超时，未收到被控端确认".to_owned());
        true
    }

    /// 重连或服务接管恢复后：若处于开启态且未被宿主机手动覆盖，生成零字号增量的重同步参数。
    pub fn reconnect_resync_params(&self) -> Option<MobileViewportFitParams> {
        if !self.enabled || self.user_overridden {
            return None;
        }
        Some(MobileViewportFitParams {
            enabled: true,
            canvas_width_pt: self.canvas_width_pt,
            canvas_height_pt: self.canvas_height_pt,
            device_pixel_ratio_x100: self.device_pixel_ratio_x100,
            is_tablet: self.is_tablet,
            font_zoom_delta: 0,
            force_restore_all: false,
        })
    }

    /// 主动断开会话时判断是否需要顺带下发一次 `force_restore_all` 立即还原远端窗口。
    pub fn take_teardown_restore_params(&mut self) -> Option<MobileViewportFitParams> {
        if !self.enabled && !self.active && self.font_zoom_steps == 0 {
            return None;
        }
        Some(self.apply_force_restore_all())
    }
}

impl MobileRemoteSession {
    /// 判断对端是否已通过 `PeerCapabilitiesExt` 宣告支持 `FEAT_MOBILE_VIEWPORT_FIT`。
    pub(crate) fn peer_supports_mobile_viewport_fit(&self) -> bool {
        self.orchestrator
            .remote_capabilities_ext()
            .or_else(|| self.rpc_hub.remote_capabilities_ext())
            .is_some_and(|ext| ext.supports(FEAT_MOBILE_VIEWPORT_FIT))
    }

    /// 开关或更新原物理屏「单窗就地自适应」画布尺寸（发送失败自动回滚本地镜像态，杜绝 UI 与远端失同步）。
    ///
    /// 约束：开启或同步新视口尺寸（`enabled == true`）要求当前不处于「观看模式」（防止观看模式下转屏改动远端窗口）；
    /// 关闭还原（`enabled == false`）只要拥有 `full_control` 即可放行，避免切入观看模式后无法还原已调整的窗口。
    pub(crate) async fn set_mobile_window_fit_inner(
        self: &Arc<Self>,
        enabled: bool,
        canvas_width_pt: i32,
        canvas_height_pt: i32,
        device_pixel_ratio_x100: i32,
        is_tablet: bool,
    ) -> Result<(), MobileError> {
        if enabled {
            self.ensure_remote_mutation_permitted("调整单窗就地自适应视口")?;
        }
        self.ensure_window_fit_supported_and_permitted().await?;
        let (prev_state, params) = {
            let mut guard = self.mirror.lock().unwrap_or_else(|p| p.into_inner());
            let prev = guard.window_fit.clone();
            let params = guard.window_fit.apply_toggle(
                enabled,
                canvas_width_pt,
                canvas_height_pt,
                device_pixel_ratio_x100,
                is_tablet,
            );
            (prev, params)
        };
        if let Err(err) = self.orchestrator.send_mobile_viewport_fit(params).await {
            self.mirror
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .window_fit = prev_state;
            return Err(err.into());
        }
        if enabled {
            let seq = self
                .mirror
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .window_fit
                .ack_seq;
            let weak = Arc::downgrade(self);
            self.runtime.tokio_rt.handle().spawn(async move {
                tokio::time::sleep(Duration::from_secs(15)).await;
                let Some(session) = weak.upgrade() else {
                    return;
                };
                let rolled = session
                    .mirror
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .window_fit
                    .on_ack_timeout(seq);
                if rolled {
                    session.emit_snapshot_changed();
                    session.listener.on_system_control_ack(
                        "MobileViewportFit".to_owned(),
                        false,
                        Some("单窗就地自适应开启超时，未收到被控端确认".to_owned()),
                    );
                }
            });
        }
        self.emit_snapshot_changed();
        Ok(())
    }

    /// 步进调整或重置（`delta == 0` -> `100%`）被控端活动窗口字号缩放：
    /// 要求先开启「单窗就地自适应」，避免下发 `enabled = false` 触发被控端短路还原并破坏本地步数计数。
    pub(crate) async fn adjust_remote_font_zoom_inner(
        &self,
        delta: i32,
    ) -> Result<(), MobileError> {
        self.ensure_remote_mutation_permitted("调整远端窗口字号缩放")?;
        self.ensure_window_fit_supported_and_permitted().await?;
        let (prev_state, params) = {
            let mut guard = self.mirror.lock().unwrap_or_else(|p| p.into_inner());
            if !guard.window_fit.enabled {
                return Err(MobileError::invalid_arg(
                    "请先开启「单窗就地自适应」后再调整远端窗口字号",
                ));
            }
            let prev = guard.window_fit.clone();
            let params = guard.window_fit.apply_font_zoom_delta(delta);
            (prev, params)
        };
        if let Err(err) = self.orchestrator.send_mobile_viewport_fit(params).await {
            self.mirror
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .window_fit = prev_state;
            return Err(err.into());
        }
        self.emit_snapshot_changed();
        Ok(())
    }

    /// 一键强制还原被控端所有被移动视口调整过的窗口尺寸、最大化态与字号缩放。
    pub(crate) async fn restore_all_remote_windows_inner(&self) -> Result<(), MobileError> {
        self.ensure_window_fit_supported_and_permitted().await?;
        let (prev_state, params) = {
            let mut guard = self.mirror.lock().unwrap_or_else(|p| p.into_inner());
            let prev = guard.window_fit.clone();
            let params = guard.window_fit.apply_force_restore_all();
            (prev, params)
        };
        if let Err(err) = self.orchestrator.send_mobile_viewport_fit(params).await {
            self.mirror
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .window_fit = prev_state;
            return Err(err.into());
        }
        self.emit_snapshot_changed();
        Ok(())
    }

    /// 记录被控端 `MobileViewportFitAck`。
    pub(crate) fn on_mobile_viewport_fit_ack(
        &self,
        active: bool,
        user_overridden: bool,
        detail: Option<String>,
    ) {
        let mut guard = self.mirror.lock().unwrap_or_else(|p| p.into_inner());
        guard.window_fit.on_ack(active, user_overridden, detail);
    }

    /// 重连或服务接管恢复后自动重同步单窗就地自适应参数（严格以 `FEAT_MOBILE_VIEWPORT_FIT` 为门禁）。
    pub(crate) async fn resync_window_fit_after_reconnect(&self) {
        let maybe_params = self
            .mirror
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .window_fit
            .reconnect_resync_params();
        let Some(params) = maybe_params else {
            return;
        };
        let supported = self.peer_supports_mobile_viewport_fit()
            || self
                .rpc_hub
                .wait_peer_capabilities_ext(Duration::from_millis(120))
                .await
                .is_some_and(|ext| ext.supports(FEAT_MOBILE_VIEWPORT_FIT));
        if supported {
            let _ = self.orchestrator.send_mobile_viewport_fit(params).await;
        } else {
            let _ = self
                .mirror
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .window_fit
                .apply_force_restore_all();
        }
    }

    async fn ensure_window_fit_supported_and_permitted(&self) -> Result<(), MobileError> {
        let full_control = is_full_control(self.orchestrator.snapshot().access_mode);
        let maybe_ext = match self
            .orchestrator
            .remote_capabilities_ext()
            .or_else(|| self.rpc_hub.remote_capabilities_ext())
        {
            Some(ext) => Some(ext),
            None => {
                self.rpc_hub
                    .wait_peer_capabilities_ext(Duration::from_millis(120))
                    .await
            }
        };
        validate_window_fit_access_and_capability(full_control, maybe_ext.as_ref())
    }
}
