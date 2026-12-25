//! 移动端远控会话聚合句柄（`MobileRemoteSession`）：
//! 统一暴露给 Kotlin 视窗与控制中心的 UniFFI 方法表，内部动作委托给 `controls`、`lifecycle` 与 `pumps` 子模块。
//!
//! @author kongweiguang

pub mod adaptive;
pub mod controls;
pub mod hid_keymap;
pub mod lifecycle;
pub mod network_reconnect;
pub mod pumps;
pub mod reconnect;
pub mod telemetry;
pub mod viewport_fit;

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64},
    },
    time::Instant,
};

use nndesk_application::{AUTO_VIRTUAL_DISPLAY_SLOT, ViewerSessionOrchestrator};
use nndesk_domain::VirtualDisplayMode;
use nndesk_protocol::{ControlMessage, IdrReason};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use lifecycle::{NonBlockingInputCmd, SessionUiMirrorState};
pub use lifecycle::{
    lookup_session_media_engine, register_session_media_engine, unregister_session_media_engine,
};

use crate::{
    error::MobileError,
    media::SessionMediaEngine,
    runtime::{MobileCoreRuntime, control_rpc::ControlRpcHub},
    types::{
        MobileInteractionMode, MobileMouseButton, MobilePowerAction, MobileQualityPreset,
        MobileSessionListener, MobileSessionSnapshot, MobileVideoFrameSink,
    },
};

/// 移动端活跃远控会话对象（UniFFI 导出）。
#[derive(uniffi::Object)]
pub struct MobileRemoteSession {
    pub(crate) handle_id: i64,
    pub(crate) runtime: Arc<MobileCoreRuntime>,
    pub(crate) orchestrator: Arc<ViewerSessionOrchestrator>,
    pub(crate) media_engine: Arc<SessionMediaEngine>,
    pub(crate) listener: Arc<dyn MobileSessionListener>,
    pub(crate) rpc_hub: Arc<ControlRpcHub>,
    pub(crate) session_closed_cancel: CancellationToken,
    pub(crate) closed_by_user: AtomicBool,
    pub(crate) service_takeover_deadline: Mutex<Option<Instant>>,
    pub(crate) service_takeover_reconnecting: AtomicBool,
    pub(crate) service_takeover_attempt: AtomicU32,
    pub(crate) service_takeover_in_flight: AtomicBool,
    pub(crate) network_reconnecting: AtomicBool,
    pub(crate) network_reconnect_attempt: AtomicU32,
    pub(crate) network_reconnect_epoch: AtomicU64,
    pub(crate) network_reconnect_in_flight: AtomicBool,
    pub(crate) reconnect_mutex: tokio::sync::Mutex<()>,
    pub(crate) mirror: Mutex<SessionUiMirrorState>,
    pub(crate) input_tx: mpsc::UnboundedSender<NonBlockingInputCmd>,
    pub(crate) telemetry_rtt: Mutex<telemetry::SharedTelemetryRttState>,
    pub(crate) latest_encode_us: AtomicU32,
    pub(crate) latest_decode_us: AtomicU32,
    pub(crate) latest_fps_x10: AtomicU32,
    pub(crate) latest_bitrate_kbps: AtomicU32,
}

#[uniffi::export]
impl MobileRemoteSession {
    /// 返回与 JNI `NnDeskNativeBridge` 绑定的安全整数句柄。
    pub fn native_handle(&self) -> i64 {
        self.handle_id
    }

    /// 返回无符号 64 位会话媒体句柄，供 Swift/C 实时音频桥接 `nndesk_session_retain_audio_handle` 获取无锁引擎指针。
    pub fn session_media_handle(&self) -> u64 {
        self.handle_id.max(0) as u64
    }

    /// 绑定宿主侧硬件视频帧接收器（如 iOS `VideoToolbox` / `AVSampleBufferVideoRenderer`），立即触发免节流 IDR 恢复。
    pub fn attach_video_sink(&self, sink: Arc<dyn MobileVideoFrameSink>) {
        self.media_engine.attach_host_video_sink(sink);
    }

    /// 解绑宿主侧硬件视频帧接收器（退后台或视图销毁时同步调用，幂等且锁外安全释放）。
    pub fn detach_video_sink(&self) {
        self.media_engine.detach_host_video_sink();
    }

    /// 接收宿主渲染器对已实际输出视频帧的确认，推进对应代次的光标呈现边界。
    /// 该回执与输入/触点反馈无关；无效显示器、已关闭会话及旧代次事件不会进入当前泵。
    pub fn notify_video_frame_rendered(
        &self,
        display_id: i32,
        frame_seq: u64,
        connection_generation: u64,
    ) {
        let Ok(display_id) = u16::try_from(display_id) else {
            return;
        };
        if self
            .closed_by_user
            .load(std::sync::atomic::Ordering::Acquire)
            || self.session_closed_cancel.is_cancelled()
        {
            return;
        }
        self.media_engine
            .notify_video_frame_rendered(display_id, frame_seq, connection_generation);
    }

    /// 同步立即解绑并释放 `AMediaCodec` / `ANativeWindow` 与宿主视频接收器。
    pub fn detach_surface(&self) {
        self.media_engine.detach_surface();
    }

    /// 读取当前完整会话状态快照。
    pub fn snapshot(&self) -> MobileSessionSnapshot {
        self.build_snapshot()
    }

    /// 切换操控模式；切至观看模式时无条件立即发送 `ReleaseAllModifiers`。
    pub fn set_control_interaction_mode(&self, mode: MobileInteractionMode) {
        // 若被控端握手仅授予只读观看权限（!is_full_control），拒绝切离 ViewOnly 并回推权威快照。
        let granted = crate::types::is_full_control(self.orchestrator.snapshot().access_mode);
        if !granted && mode != MobileInteractionMode::ViewOnly {
            self.emit_snapshot_changed();
            return;
        }
        {
            let mut guard = self.mirror.lock().unwrap_or_else(|p| p.into_inner());
            guard.interaction_mode = mode;
        }
        if mode == MobileInteractionMode::ViewOnly {
            let _ = self
                .input_tx
                .send(NonBlockingInputCmd::ForceReleaseModifiers);
        }
        self.emit_snapshot_changed();
    }

    /// 0ms 非阻塞发送 `[0.0, 1.0]` 归一化绝对鼠标位置。
    pub fn send_mouse_move_unit(&self, display_id: i32, x_unit: f32, y_unit: f32) {
        self.dispatch_mouse_move_unit(display_id, x_unit, y_unit);
    }

    /// 0ms 非阻塞发送 `0..=65535` 整数归一化绝对鼠标位置。
    pub fn send_mouse_move_norm(&self, display_id: i32, x_norm: i32, y_norm: i32) {
        self.dispatch_mouse_move_norm(display_id, x_norm, y_norm);
    }

    /// 0ms 非阻塞发送相对鼠标位移增量 `(dx, dy)`。
    pub fn send_mouse_relative(&self, dx: i32, dy: i32) {
        self.dispatch_mouse_relative(dx, dy);
    }

    /// 0ms 非阻塞发送鼠标按键按下/抬起（可选携带归一化点击坐标）。
    pub fn send_mouse_button(
        &self,
        button: MobileMouseButton,
        pressed: bool,
        display_id: i32,
        x_unit: Option<f32>,
        y_unit: Option<f32>,
    ) {
        self.dispatch_mouse_button(button, pressed, display_id, x_unit, y_unit);
    }

    /// 0ms 非阻塞发送平滑或刻度滚轮事件。
    pub fn send_mouse_wheel(&self, delta_x: i32, delta_y: i32, high_resolution: bool) {
        self.dispatch_mouse_wheel(delta_x, delta_y, high_resolution);
    }

    /// 0ms 非阻塞发送单个 USB HID 按键按下/抬起事件。
    pub fn send_hid_key(&self, hid_usage: i32, pressed: bool, modifiers_mask: i32) {
        self.dispatch_hid_key(hid_usage, pressed, modifiers_mask);
    }

    /// 0ms 非阻塞发送完整组合键序列（先顺序按下、后逆序抬起）。
    pub fn send_key_combo(&self, hid_usages: Vec<i32>) {
        self.dispatch_key_combo(&hid_usages);
    }

    /// 0ms 非阻塞发送中文输入法整句或任意 Unicode 文本。
    pub fn send_text(&self, text: String) {
        self.dispatch_text(text);
    }

    /// 失焦、退后台或粘滞键重置时无条件释放远端全部修饰键。
    pub fn release_all_modifiers(&self) {
        let _ = self
            .input_tx
            .send(NonBlockingInputCmd::ForceReleaseModifiers);
    }

    /// 切换观察的远端物理或虚拟显示器。
    pub async fn switch_display(self: Arc<Self>, display_id: i32) -> Result<(), MobileError> {
        let s = Arc::clone(&self);
        self.runtime
            .spawn_on_tokio(async move {
                s.media_engine.notify_display_switching();
                s.orchestrator
                    .switch_display(display_id.max(0) as u16)
                    .await?;
                s.emit_snapshot_changed();
                Ok(())
            })
            .await
    }

    /// 手动新增一块扩展虚拟显示器（使用 `AUTO_VIRTUAL_DISPLAY_SLOT` 自动分配空闲槽位以支持多块虚拟屏并存）。
    pub async fn create_virtual_display(
        self: Arc<Self>,
        width: i32,
        height: i32,
        refresh_hz: i32,
    ) -> Result<(), MobileError> {
        let s = Arc::clone(&self);
        self.runtime
            .spawn_on_tokio(async move {
                s.orchestrator
                    .attach_virtual_display(
                        AUTO_VIRTUAL_DISPLAY_SLOT,
                        width.clamp(800, 3840) as u32,
                        height.clamp(600, 2160) as u32,
                        refresh_hz.clamp(30, 120) as u32,
                        VirtualDisplayMode::Extend,
                    )
                    .await?;
                Ok(())
            })
            .await
    }

    /// 移除指定 `display_id` 的虚拟显示器（独占屏先成功 detach 再转入物理屏恢复等待）。
    pub async fn remove_virtual_display(
        self: Arc<Self>,
        display_id: i32,
    ) -> Result<(), MobileError> {
        let s = Arc::clone(&self);
        self.runtime
            .spawn_on_tokio(async move {
                let target = display_id.max(0) as u16;
                s.orchestrator.detach_virtual_display(target).await?;
                s.with_adaptive(|state| state.forget_if_matches(target));
                s.emit_snapshot_changed();
                Ok(())
            })
            .await
    }

    /// 一键开关「自适应手机屏幕比例虚拟屏」（默认扩展模式，保留旧 FFI 签名兼容 iOS/Android）。
    pub async fn set_adaptive_mobile_display(
        self: Arc<Self>,
        enabled: bool,
        phone_width_px: i32,
        phone_height_px: i32,
        refresh_hz: i32,
    ) -> Result<(), MobileError> {
        self.set_adaptive_mobile_display_mode(
            enabled,
            false,
            phone_width_px,
            phone_height_px,
            refresh_hz,
        )
        .await
    }

    /// 一键开关「自适应手机屏幕比例虚拟屏」并指定扩展 / Windows 独占超级屏模式。
    pub async fn set_adaptive_mobile_display_mode(
        self: Arc<Self>,
        enabled: bool,
        exclusive: bool,
        phone_width_px: i32,
        phone_height_px: i32,
        refresh_hz: i32,
    ) -> Result<(), MobileError> {
        let s = Arc::clone(&self);
        self.runtime
            .spawn_on_tokio(async move {
                s.apply_adaptive_display_inner(
                    enabled,
                    exclusive,
                    phone_width_px,
                    phone_height_px,
                    refresh_hz,
                )
                .await
            })
            .await
    }

    /// 调整远端显示器 DPI 缩放比例。
    pub async fn set_display_dpi_scale(
        self: Arc<Self>,
        display_id: i32,
        scale_percent: i32,
    ) -> Result<(), MobileError> {
        let s = Arc::clone(&self);
        self.runtime
            .spawn_on_tokio(async move {
                s.orchestrator
                    .set_display_dpi_scale(
                        display_id.max(0) as u16,
                        scale_percent.clamp(100, 250) as u16,
                    )
                    .await?;
                Ok(())
            })
            .await
    }

    /// 运行期热切换画质档位与目标帧率。
    pub async fn set_stream_quality(
        self: Arc<Self>,
        preset: MobileQualityPreset,
        target_fps: i32,
    ) -> Result<(), MobileError> {
        let s = Arc::clone(&self);
        self.runtime
            .spawn_on_tokio(async move { s.apply_stream_quality_inner(preset, target_fps).await })
            .await
    }

    /// 切换本次会话「强制安全中转（Relay）」，同步锁死底层 Iroh Endpoint 出站拨号策略。
    pub async fn set_force_relay(self: Arc<Self>, enabled: bool) -> Result<(), MobileError> {
        let s = Arc::clone(&self);
        self.runtime
            .spawn_on_tokio(async move {
                s.runtime
                    .transport_hub
                    .current_transport()
                    .set_force_relay(enabled);
                s.orchestrator.set_force_relay(enabled).await?;
                s.emit_snapshot_changed();
                Ok(())
            })
            .await
    }

    /// 立即向被控端请求编码一个 IDR 关键帧。
    pub async fn request_idr(self: Arc<Self>) -> Result<(), MobileError> {
        let s = Arc::clone(&self);
        self.runtime
            .spawn_on_tokio(async move {
                s.orchestrator.request_idr(IdrReason::ManualRefresh).await?;
                Ok(())
            })
            .await
    }

    /// 切换手机本地播放静音。
    pub async fn set_local_audio_muted(self: Arc<Self>, muted: bool) -> Result<(), MobileError> {
        self.media_engine.audio().set_local_muted(muted);
        self.emit_snapshot_changed();
        Ok(())
    }

    /// 开关手机麦克风 Opus 语音上行透传。
    pub async fn set_mic_passthrough(self: Arc<Self>, enabled: bool) -> Result<(), MobileError> {
        let s = Arc::clone(&self);
        self.runtime
            .spawn_on_tokio(async move {
                s.send_raw_control(ControlMessage::SetMicPassthrough { enabled })
                    .await?;
                s.media_engine.audio().set_mic_enabled(enabled);
                s.mirror
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .mic_passthrough_enabled = enabled;
                s.emit_snapshot_changed();
                Ok(())
            })
            .await
    }

    /// 开关被控端电脑扬声器静音运行。
    pub async fn set_host_audio_muted(self: Arc<Self>, muted: bool) -> Result<(), MobileError> {
        let s = Arc::clone(&self);
        self.runtime
            .spawn_on_tokio(async move {
                s.send_raw_control(ControlMessage::MuteHostAudio { muted })
                    .await?;
                s.mirror
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .host_audio_muted = muted;
                s.emit_snapshot_changed();
                Ok(())
            })
            .await
    }

    /// 开关被控端全屏防窥隐私黑屏幕布。
    pub async fn set_privacy_curtain(self: Arc<Self>, enabled: bool) -> Result<(), MobileError> {
        let s = Arc::clone(&self);
        self.runtime
            .spawn_on_tokio(async move { s.apply_privacy_curtain_inner(enabled).await })
            .await
    }

    /// 设置断开远控时是否自动锁定远端电脑屏幕。
    pub async fn set_auto_lock_on_disconnect(
        self: Arc<Self>,
        enabled: bool,
    ) -> Result<(), MobileError> {
        self.mirror
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .auto_lock_on_disconnect = enabled;
        self.emit_snapshot_changed();
        Ok(())
    }

    /// 发送远端电源或安全组合指令。
    pub async fn send_power_action(
        self: Arc<Self>,
        action: MobilePowerAction,
    ) -> Result<(), MobileError> {
        let s = Arc::clone(&self);
        self.runtime
            .spawn_on_tokio(async move { s.send_power_action_inner(action).await })
            .await
    }

    /// 请求被控端安装或启用高权限系统服务以解除 Windows UIPI / 锁屏安全桌面拦截。
    ///
    /// 设计原因与约束：仅在具备完整控制授权时发送 `ControlMessage::RequestInputElevation`，
    /// 避免只读观看会话越权触发被控端 UAC 提权弹窗。
    pub async fn request_input_elevation(self: Arc<Self>) -> Result<(), MobileError> {
        let s = Arc::clone(&self);
        self.runtime
            .spawn_on_tokio(async move { s.request_input_elevation_inner().await })
            .await
    }

    /// 将手机剪贴板文本同步发送至远端电脑。
    pub async fn send_clipboard_text(self: Arc<Self>, text: String) -> Result<(), MobileError> {
        let s = Arc::clone(&self);
        self.runtime
            .spawn_on_tokio(async move { s.send_clipboard_text_inner(text).await })
            .await
    }

    /// 开关或更新原物理屏免驱动「单窗就地自适应」（在 macOS 与未装虚拟屏驱动的 Windows 主机上均 100% 可用）。
    pub async fn set_mobile_window_fit(
        self: Arc<Self>,
        enabled: bool,
        canvas_width_pt: i32,
        canvas_height_pt: i32,
        device_pixel_ratio_x100: i32,
        is_tablet: bool,
    ) -> Result<(), MobileError> {
        let s = Arc::clone(&self);
        self.runtime
            .spawn_on_tokio(async move {
                s.set_mobile_window_fit_inner(
                    enabled,
                    canvas_width_pt,
                    canvas_height_pt,
                    device_pixel_ratio_x100,
                    is_tablet,
                )
                .await
            })
            .await
    }

    /// 步进调整被控端活动窗口字号缩放（`delta < 0` 缩小 `A-`、`delta > 0` 放大 `A+`、`delta == 0` 归零回 `100%`）。
    pub async fn adjust_remote_font_zoom(self: Arc<Self>, delta: i32) -> Result<(), MobileError> {
        let s = Arc::clone(&self);
        self.runtime
            .spawn_on_tokio(async move { s.adjust_remote_font_zoom_inner(delta).await })
            .await
    }

    /// 一键强制还原被控端全部被视口调整过的窗口几何尺寸、最大化态与字号缩放。
    pub async fn restore_all_remote_windows(self: Arc<Self>) -> Result<(), MobileError> {
        let s = Arc::clone(&self);
        self.runtime
            .spawn_on_tokio(async move { s.restore_all_remote_windows_inner().await })
            .await
    }

    /// 手动触发断线重连。
    pub async fn reconnect(self: Arc<Self>) -> Result<MobileSessionSnapshot, MobileError> {
        let s = Arc::clone(&self);
        self.runtime
            .spawn_on_tokio(async move {
                s.trigger_network_reconnect().await?;
                Ok(s.build_snapshot())
            })
            .await
    }

    /// 优雅退出远控会话：停硬解、释放修饰键、拔除自适应虚拟屏、按需锁屏并关闭 QUIC 连接。
    pub async fn disconnect(self: Arc<Self>, reason: String) -> Result<(), MobileError> {
        let s = Arc::clone(&self);
        self.runtime
            .spawn_on_tokio(async move { s.disconnect_inner(&reason).await })
            .await
    }
}
