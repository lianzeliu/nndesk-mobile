//! 远控会话实时遥测聚合（真实路径、同子网本机出口 IP、一阶差分抖动、上行码率与被控端硬编状态）及服务接管回执识别。
//!
//! @author kongweiguang

use std::collections::VecDeque;
use std::sync::{Arc, atomic::Ordering};
use std::time::{Duration, Instant};

use nndesk_application::ports::transport::{
    PeerConnectionStats, PeerPathIdentity, PeerTransport, TransportEndpoint,
};
use nndesk_domain::{SessionGeneration, TelemetrySnapshot, VideoCodecKind, compute_rtt_stats};
use nndesk_protocol::{SystemControlKind, compute_frame_delay_ms};

use crate::session::MobileRemoteSession;

/// 共享 RTT 历史窗口容量，维持 1Hz 下约 16 秒的诊断与抖动统计跨度。
pub(crate) const RTT_HISTORY_CAPACITY: usize = 16;

/// 路径身份同步结果：区分过期代次、路径未变与发生切换（含跨泵 ABA 往返）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PathSyncOutcome {
    StaleGeneration,
    Unchanged,
    Changed,
}

/// 由单一互斥锁保护的遥测 RTT 共享状态，将所属代次与活跃路径身份原子绑定，
/// 杜绝重连时旧泵写回旧样本，也杜绝控制泵与定时刷新在同代次内拼出跨路径混合快照。
#[derive(Debug)]
pub(crate) struct SharedTelemetryRttState {
    owner_generation: Option<SessionGeneration>,
    owner_path: Option<PeerPathIdentity>,
    latest_rtt_ms: u32,
    latest_rtt_at: Option<Instant>,
    latest_jitter_ms: u32,
    history: VecDeque<u32>,
}

impl Default for SharedTelemetryRttState {
    fn default() -> Self {
        Self::new()
    }
}

impl SharedTelemetryRttState {
    /// 创建预分配容量的空共享状态，确保 1Hz 更新原地完成无临时堆分配。
    pub(crate) fn new() -> Self {
        Self {
            owner_generation: None,
            owner_path: None,
            latest_rtt_ms: 0,
            latest_rtt_at: None,
            latest_jitter_ms: 0,
            history: VecDeque::with_capacity(RTT_HISTORY_CAPACITY),
        }
    }

    /// 仅当新代次大于当前所有者时接管并清零；同代次重复接管保持幂等，不清空已采集样本。
    pub(crate) fn claim_generation(&mut self, generation: SessionGeneration) -> bool {
        if self
            .owner_generation
            .is_some_and(|current| generation.0 < current.0)
        {
            return false;
        }
        if self.owner_generation == Some(generation) {
            return true;
        }
        self.owner_generation = Some(generation);
        self.owner_path = None;
        self.clear_samples();
        true
    }

    /// 同锁校验代次并同步当前路径身份；路径变更时原子清零 RTT、抖动与历史窗口并返回结果。
    pub(crate) fn sync_path(
        &mut self,
        generation: SessionGeneration,
        path: PeerPathIdentity,
    ) -> PathSyncOutcome {
        if self.owner_generation != Some(generation) {
            return PathSyncOutcome::StaleGeneration;
        }
        if self.owner_path != Some(path) {
            self.owner_path = Some(path);
            self.latest_rtt_ms = 0;
            self.latest_jitter_ms = 0;
            self.history.clear();
            return PathSyncOutcome::Changed;
        }
        PathSyncOutcome::Unchanged
    }

    /// 同锁校验代次与路径身份后更新最新 HUD 中位 RTT。
    pub(crate) fn set_latest_rtt(
        &mut self,
        generation: SessionGeneration,
        path: PeerPathIdentity,
        rtt_ms: u32,
    ) -> bool {
        if self.owner_generation != Some(generation) || self.owner_path != Some(path) {
            return false;
        }
        self.latest_rtt_ms = rtt_ms;
        self.latest_rtt_at = Some(Instant::now());
        true
    }

    /// 同锁校验代次与路径身份后追加一个 1Hz 历史样本并原地重算一阶差分抖动。
    pub(crate) fn record_history_sample(
        &mut self,
        generation: SessionGeneration,
        path: PeerPathIdentity,
        rtt_ms: u32,
    ) -> bool {
        if self.owner_generation != Some(generation) || self.owner_path != Some(path) {
            return false;
        }
        if self.history.len() >= RTT_HISTORY_CAPACITY {
            self.history.pop_front();
        }
        self.history.push_back(rtt_ms);
        self.latest_rtt_at = Some(Instant::now());
        self.latest_jitter_ms = compute_rtt_stats(self.history.make_contiguous()).jitter_ms;
        true
    }

    fn clear_samples(&mut self) {
        self.latest_rtt_ms = 0;
        self.latest_rtt_at = None;
        self.latest_jitter_ms = 0;
        self.history.clear();
    }

    pub(crate) fn is_current_generation(&self, generation: SessionGeneration) -> bool {
        self.owner_generation == Some(generation)
    }

    /// 按代次与路径身份校验读取 `(latest_rtt_ms, latest_jitter_ms)`；任一不匹配时返回 `(0, 0)`。
    pub(crate) fn snapshot_rtt(
        &self,
        generation: SessionGeneration,
        path: PeerPathIdentity,
    ) -> (u32, u32) {
        if self.owner_generation != Some(generation) || self.owner_path != Some(path) {
            return (0, 0);
        }
        // 卡顿时 Pong 不再回来，旧低 RTT 不能一直挂在 HUD 上误导：
        // 超过 3 个慢速 Ping 周期未更新即失效（显示未知而非旧值）。
        let fresh = self
            .latest_rtt_at
            .is_some_and(|at| at.elapsed() <= Duration::from_secs(3));
        if fresh {
            (self.latest_rtt_ms, self.latest_jitter_ms)
        } else {
            (0, 0)
        }
    }

    /// 按代次与路径身份校验导出当前 RTT 历史样本副本；任一不匹配时返回空集合。
    #[cfg(test)]
    pub(crate) fn history_vec(
        &self,
        generation: SessionGeneration,
        path: PeerPathIdentity,
    ) -> Vec<u32> {
        if self.owner_generation != Some(generation) || self.owner_path != Some(path) {
            return Vec::new();
        }
        self.history.iter().copied().collect()
    }
}

/// 判定一条 `SystemControlAck` 是否表示被控端即将退出桌面进程并由高权限系统服务接管托管。
pub fn is_service_takeover_ack(
    action: SystemControlKind,
    accepted: bool,
    detail: Option<&str>,
) -> bool {
    if !accepted {
        return false;
    }
    action == SystemControlKind::HostServiceTakeover
        || (action == SystemControlKind::InputElevationRequired
            && detail.is_some_and(|text| text.contains("自动切换至服务托管")))
}

/// 遥测扩展字段包（补充本机出口 IP、RTT 抖动、被控端真实硬编状态与采集后端）。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TelemetryExtFields {
    pub local_addr: Option<String>,
    pub jitter_ms: u32,
    pub host_hw_encode: Option<bool>,
    pub capture_backend: Option<String>,
}

/// 单帧编解码与帧率码率基础指标（收敛参数个数，零 `#[allow]`）。
#[derive(Clone, Copy, Debug)]
pub struct TelemetryMediaSample {
    pub rtt_ms: u32,
    pub encode_us: u32,
    pub decode_us: u32,
    pub fps: f32,
    pub bitrate_kbps: u32,
    pub video_meta: (u32, u32, Option<VideoCodecKind>, bool),
}

/// 构造诚实的会话遥测快照（保持既有 7 参数签名向后兼容外置单测）。
pub fn build_telemetry_snapshot(
    stats: &PeerConnectionStats,
    rtt_ms: u32,
    encode_us: u32,
    decode_us: u32,
    fps: f32,
    bitrate_kbps: u32,
    video_meta: (u32, u32, Option<VideoCodecKind>, bool),
) -> TelemetrySnapshot {
    build_telemetry_snapshot_with_ext(
        stats,
        TelemetryMediaSample {
            rtt_ms,
            encode_us,
            decode_us,
            fps,
            bitrate_kbps,
            video_meta,
        },
        TelemetryExtFields::default(),
    )
}

/// 构造携带完整地址、抖动与被控端硬编扩展状态的会话遥测快照。
/// 升级阶段与脱敏诊断沿用传输层采样，因为当前路径无法区分探测、冷却及失败原因。
/// 基础构造无帧级色深观测，`color_depth` 缺省为 `None`，由会话采样层在协商结果可用时补齐。
pub fn build_telemetry_snapshot_with_ext(
    stats: &PeerConnectionStats,
    sample: TelemetryMediaSample,
    ext: TelemetryExtFields,
) -> TelemetrySnapshot {
    let effective_rtt = if sample.rtt_ms > 0 {
        sample.rtt_ms
    } else {
        stats.rtt_ms
    };
    let (w, h, codec, hw_accel) = sample.video_meta;
    TelemetrySnapshot {
        path_kind: stats.path_kind,
        p2p_upgrade_phase: stats.p2p_upgrade_phase,
        p2p_diagnostics: stats.p2p_diagnostics.clone(),
        rtt_ms: effective_rtt,
        encode_ms: sample.encode_us as f32 / 1_000.0,
        decode_ms: sample.decode_us as f32 / 1_000.0,
        e2e_est_ms: effective_rtt / 2
            + compute_frame_delay_ms(sample.encode_us, sample.decode_us) as u32,
        fps: sample.fps,
        bitrate_kbps: sample.bitrate_kbps,
        packet_loss_pct: stats.packet_loss_pct,
        width: w,
        height: h,
        codec,
        hw_accelerated: hw_accel,
        chroma: None,
        color_depth: None,
        remote_addr: stats.remote_addr.clone(),
        local_addr: ext.local_addr,
        tx_bitrate_kbps: stats.tx_bitrate_kbps,
        jitter_ms: ext.jitter_ms,
        host_hw_encode: ext.host_hw_encode,
        capture_backend: ext.capture_backend,
    }
}

/// 在调用 `stats()` 前后复核活跃路径身份并同步共享 RTT 状态，
/// 确保控制泵与定时刷新都不会将旧路径 RTT 与新路径 `stats()` 拼成混合快照。
pub(crate) fn sample_consistent_stats_for_refresh(
    transport: &dyn PeerTransport,
    shared: &std::sync::Mutex<SharedTelemetryRttState>,
    generation: SessionGeneration,
) -> Option<(PeerPathIdentity, PeerConnectionStats)> {
    let before_path = transport.active_path_identity();
    if shared
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .sync_path(generation, before_path)
        == PathSyncOutcome::StaleGeneration
    {
        return None;
    }
    let stats = transport.stats();
    let after_path = transport.active_path_identity();
    if after_path != before_path {
        let _ = shared
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .sync_path(generation, after_path);
        return None;
    }
    Some((after_path, stats))
}

/// 从活跃传输与会话媒体引擎采样并刷新当前代次遥测快照（经由统一路径一致性守卫）。
pub(crate) fn refresh_session_telemetry(
    session: &Arc<MobileRemoteSession>,
    transport: &Arc<dyn PeerTransport>,
    generation: SessionGeneration,
) {
    if let Some((path, stats)) =
        sample_consistent_stats_for_refresh(transport.as_ref(), &session.telemetry_rtt, generation)
    {
        refresh_session_telemetry_with_stats(session, generation, path, stats);
    }
}

/// 复用调用方已通过路径一致性校验的单次 `(PeerPathIdentity, PeerConnectionStats)` 刷新遥测快照。
pub(crate) fn refresh_session_telemetry_with_stats(
    session: &Arc<MobileRemoteSession>,
    generation: SessionGeneration,
    path: PeerPathIdentity,
    stats: PeerConnectionStats,
) {
    let (rtt_ms, jitter_ms) = session
        .telemetry_rtt
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .snapshot_rtt(generation, path);
    let sample = TelemetryMediaSample {
        rtt_ms,
        encode_us: session.latest_encode_us.load(Ordering::Relaxed),
        decode_us: session.latest_decode_us.load(Ordering::Relaxed),
        fps: session.latest_fps_x10.load(Ordering::Relaxed) as f32 / 10.0,
        bitrate_kbps: session.latest_bitrate_kbps.load(Ordering::Relaxed),
        video_meta: session.media_engine.video_telemetry_meta(),
    };
    let local_addrs = session.runtime.transport_hub.local_direct_addrs();
    let local_addr = nndesk_transport::stats::select_local_display_ip_for_remote(
        stats.path_kind,
        &local_addrs,
        stats.remote_addr.as_deref(),
    );
    let peer_ext = session
        .orchestrator
        .remote_capabilities_ext()
        .or_else(|| session.rpc_hub.remote_capabilities_ext());
    let ext = TelemetryExtFields {
        local_addr,
        jitter_ms,
        host_hw_encode: peer_ext.as_ref().map(|e| e.hw_encode),
        capture_backend: peer_ext
            .map(|e| e.capture_backend)
            .filter(|s| !s.trim().is_empty()),
    };

    let negotiated_color_depth = session
        .orchestrator
        .snapshot()
        .negotiated
        .map(|negotiated| negotiated.color_depth);
    let mut snap = build_telemetry_snapshot_with_ext(&stats, sample, ext);
    snap.color_depth = negotiated_color_depth;
    let _ = session.orchestrator.record_telemetry(generation, snap);
    session.emit_snapshot_changed();
}
