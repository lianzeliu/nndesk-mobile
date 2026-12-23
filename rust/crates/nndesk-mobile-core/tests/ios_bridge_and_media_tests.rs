//! iOS 共享内核桥接与实时媒体专项外置测试（`ios_bridge_and_media_tests`）：
//! 1. 验证 `MobileRuntimeConfig` 默认/显式 `client_os = "ios"`、默认设备名 `"nnDesk iOS"`、
//!    自建服信任上报（不注册设备行）+ 机器列表只读同步与安全密钥库脱敏通用报错；
//! 2. 验证 `attach_host_video_sink` / `detach_host_video_sink` 的免节流 `DecoderReset` IDR 触发、
//!    HEVC `VPS/SPS/PPS` 关键帧前置补齐、`hw_accelerated` 遥测准确性，以及回调内同步重入零死锁铁律；
//! 3. 验证硬实时 C-ABI（`nndesk_session_retain_audio_handle` / `nndesk_audio_pull_f32_planar` /
//!    `nndesk_audio_push_mic_pcm16` / `nndesk_audio_release_handle`）跨栈分块双声道平面拆分、静音清零与并发销毁防 UAF。
//!
//! @author kongweiguang

mod common;

use std::{
    f32::consts::PI,
    ptr,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use nndesk_domain::VideoCodecKind;
use nndesk_infrastructure::MasterKeyProvider;
use nndesk_media::audio::{OPUS_FRAME_SAMPLES_PER_CHANNEL, OpusAudioDecoder, OpusAudioEncoder};
use nndesk_mobile_core::{
    MobileAuthKind, MobileConnectRequest, MobileCoreRuntime, MobileEncodedVideoFrame,
    MobileInteractionMode, MobileQualityPreset, MobileRuntimeConfig, MobileSessionPhase,
    MobileVideoCodec, MobileVideoFrameSink,
    c_media_bridge::{
        nndesk_audio_pull_f32_planar, nndesk_audio_push_mic_pcm16, nndesk_audio_release_handle,
        nndesk_session_retain_audio_handle,
    },
    media::SessionMediaEngine,
    security_adapter::ForeignKeystoreMasterKeyAdapter,
    session::{register_session_media_engine, unregister_session_media_engine},
};
use nndesk_protocol::{DatagramPacket, FrameFlags, IdrReason, VideoFrameHeader, WireVideoCodec};
use tempfile::tempdir;

use common::{CorruptShortKeychainMock, InMemoryKeychainMock, spawn_mock_ios_account_server};

#[test]
fn ios_runtime_defaults_to_ios_controller_identity_and_neutral_keystore_messages() {
    // 1. 验证安全密钥库错误文案不泄漏硬编码 "Android Keystore"
    let bad_adapter = ForeignKeystoreMasterKeyAdapter::new(Arc::new(CorruptShortKeychainMock));
    let err_msg = bad_adapter
        .load_master_key()
        .expect_err("short master key must fail")
        .to_string();
    assert!(
        !err_msg.contains("Android Keystore"),
        "iOS security adapter error must not mention Android Keystore: {err_msg}"
    );
    assert!(err_msg.contains("宿主安全密钥库"));

    // 2. 验证宿主机 client_os = None 且空设备名时自动推导为 os="ios" 与 "nnDesk iOS"
    let dir = tempdir().expect("tempdir");
    let keychain = Arc::new(InMemoryKeychainMock::default());
    let rt = MobileCoreRuntime::create(
        MobileRuntimeConfig {
            files_dir: dir.path().join("support").to_string_lossy().into_owned(),
            cache_dir: dir.path().join("caches").to_string_lossy().into_owned(),
            device_name: String::new(),
            client_os: None,
        },
        keychain,
    )
    .expect("create ios runtime");

    assert_eq!(rt.client_os(), "ios");
    assert_eq!(rt.load_settings().device_name, "nnDesk iOS");

    // 空访问密钥不发同步请求；先填好密钥再登录才会 trust/report + GET machines。
    let mut settings = rt.load_settings();
    settings.access_key = "test-key-123".to_owned();
    Arc::clone(&rt)
        .save_settings(settings)
        .expect("save access key");

    let ios_ep = rt.local_endpoint_id();
    let mac_host_ep = "11223344556677889900aabbccddeeff11223344556677889900aabbccddeeff";
    let android_peer_ep = "ffeeddccbbaa00998877665544332211ffeeddccbbaa00998877665544332211";
    let (srv_addr, captured_trust_body) =
        spawn_mock_ios_account_server(ios_ep, mac_host_ep, android_peer_ep);
    let snap = block_on_current_thread(Arc::clone(&rt).login_account(
        format!("http://{srv_addr}"),
        "qa_ios_user".to_owned(),
        "pass123".to_owned(),
    ))
    .expect("ios login_account");

    let trust_req = captured_trust_body.lock().unwrap().clone();
    assert!(
        trust_req.contains(&format!(r#""endpoint_id":"{}""#, rt.local_endpoint_id())),
        "must report own endpoint for trust, got: {trust_req}"
    );
    assert!(
        !trust_req.contains("controller") && !trust_req.contains("/devices/register"),
        "phone must not register a device row, got: {trust_req}"
    );
    // 不按 os 过滤：macos + android 两台机器全显示，计数与卡片一致。
    assert_eq!(snap.synced_host_count, 2);

    let hosts = rt.list_devices().expect("list synced hosts");
    assert_eq!(hosts.len(), 2);
    let mac = hosts
        .iter()
        .find(|h| h.endpoint_id == mac_host_ep)
        .expect("mac machine shown");
    assert_eq!(mac.custom_alias.as_deref(), Some("666"));
    assert!(mac.same_account_trusted);
}

struct ReentrantCheckingVideoSink {
    engine_ref: OnceLock<Arc<SessionMediaEngine>>,
    frames: Mutex<Vec<MobileEncodedVideoFrame>>,
    detach_on_frame_index: usize,
    reentrant_queries: AtomicUsize,
}

impl MobileVideoFrameSink for ReentrantCheckingVideoSink {
    fn on_video_frame(&self, frame: MobileEncodedVideoFrame) {
        if let Some(engine) = self.engine_ref.get() {
            // 若 push_video_frame 违规持有 self.video 互斥锁跨回调，此处同线程重入锁将立即死锁！
            let (w, h, codec, hw) = engine.video_telemetry_meta();
            assert_eq!(w, frame.width);
            assert_eq!(h, frame.height);
            assert_eq!(codec, Some(VideoCodecKind::Hevc));
            assert!(hw);
            assert!(engine.is_surface_attached());
            let _ = engine.peek_pending_idr();
            self.reentrant_queries.fetch_add(1, Ordering::SeqCst);

            let next_idx = self.frames.lock().unwrap().len() + 1;
            if next_idx == self.detach_on_frame_index {
                engine.detach_host_video_sink();
            }
        }
        self.frames.lock().unwrap().push(frame);
    }
}

#[test]
fn video_sink_delivers_outside_mutex_prepends_hevc_params_and_updates_hw_telemetry() {
    let engine = Arc::new(SessionMediaEngine::new());
    engine.update_stream_params(VideoCodecKind::Hevc, 2560, 1440);
    let _ = engine.take_pending_idr();

    // 挂载宿主 Sink 前 hw_accelerated 必须为 false
    assert!(!engine.video_telemetry_meta().3);
    assert!(!engine.is_surface_attached());

    let sink = Arc::new(ReentrantCheckingVideoSink {
        engine_ref: OnceLock::new(),
        frames: Mutex::new(Vec::new()),
        detach_on_frame_index: 2,
        reentrant_queries: AtomicUsize::new(0),
    });
    let _ = sink.engine_ref.set(Arc::clone(&engine));

    // 挂载宿主 Sink 必须置位 hw_accelerated = true 并立即产生免节流 DecoderReset 请求
    engine.attach_host_video_sink(sink.clone());
    assert!(engine.is_surface_attached());
    assert!(engine.video_telemetry_meta().3);
    assert_eq!(engine.take_pending_idr(), Some(IdrReason::DecoderReset));

    // 首帧若为非 IDR P 帧（HEVC TRAIL_R type=1 -> byte0=0x02），必须被门控拦截且不触发回调
    let hevc_p_nal = [0x00, 0x00, 0x00, 0x01, 0x02, 0x01, 0xAA, 0xBB];
    let p_hdr = VideoFrameHeader::new(1, 10_000, 0, WireVideoCodec::Hevc, FrameFlags::empty(), 8);
    let p_out = engine.push_video_frame(&p_hdr, &hevc_p_nal);
    assert!(!p_out.decoded_or_accepted);
    assert!(sink.frames.lock().unwrap().is_empty());

    // 在守护线程内带 2s 超时运行推帧，若发生重入死锁则测试快速失败而非无限挂起
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let engine_worker = Arc::clone(&engine);
    std::thread::spawn(move || {
        // 第 1 帧：带完整 HEVC VPS(32->0x40)/SPS(33->0x42)/PPS(34->0x44) + IDR_W_RADL(19->0x26)
        let hevc_full_idr = [
            0x00, 0x00, 0x00, 0x01, 0x40, 0x01, 0x0C, 0x01, // VPS
            0x00, 0x00, 0x00, 0x01, 0x42, 0x01, 0x01, 0x60, // SPS
            0x00, 0x00, 0x00, 0x01, 0x44, 0x01, 0xC1, 0x73, // PPS
            0x00, 0x00, 0x00, 0x01, 0x26, 0x01, 0xAF, 0x11, // IDR
        ];
        let idr1_hdr = VideoFrameHeader::new(
            2,
            20_000,
            0,
            WireVideoCodec::Hevc,
            FrameFlags::empty().with(FrameFlags::KEY_FRAME),
            hevc_full_idr.len() as u32,
        );
        assert!(
            engine_worker
                .push_video_frame(&idr1_hdr, &hevc_full_idr)
                .decoded_or_accepted
        );

        // 第 2 帧：仅含裸 IDR Slice（省略 VPS/SPS/PPS），验证 Rust 自动补齐参数集并在回调内安全重入 detach_host_video_sink
        let bare_hevc_idr = [0x00, 0x00, 0x00, 0x01, 0x26, 0x01, 0xCC, 0xDD];
        let idr2_hdr = VideoFrameHeader::new(
            3,
            36_666,
            0,
            WireVideoCodec::Hevc,
            FrameFlags::empty().with(FrameFlags::KEY_FRAME),
            bare_hevc_idr.len() as u32,
        );
        assert!(
            engine_worker
                .push_video_frame(&idr2_hdr, &bare_hevc_idr)
                .decoded_or_accepted
        );
        let _ = done_tx.send(());
    });

    done_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("push_video_frame must release mutex before invoking MobileVideoFrameSink");

    assert_eq!(sink.reentrant_queries.load(Ordering::SeqCst), 2);
    // 第 2 帧回调内调用了 detach_host_video_sink，此刻表面与硬解状态必须已干净归零
    assert!(!engine.is_surface_attached());
    assert!(!engine.video_telemetry_meta().3);

    let received = sink.frames.lock().unwrap();
    assert_eq!(received.len(), 2);
    assert_eq!(received[1].codec, MobileVideoCodec::Hevc);
    assert!(received[1].is_keyframe);
    assert_eq!(received[1].timestamp_us, 36_666);
    // 验证第 2 帧裸 IDR 前已被自动补齐缓存的 VPS(0x40) / SPS(0x42) / PPS(0x44)
    assert!(
        received[1]
            .annex_b_data
            .starts_with(&[0x00, 0x00, 0x00, 0x01, 0x40, 0x01]),
        "bare IDR frame must have cached VPS/SPS/PPS prepended"
    );
}

#[test]
fn c_abi_planar_f32_audio_deinterleaves_batches_zeros_underrun_and_survives_session_teardown() {
    // 非法句柄必须返回空指针，且空指针释放/拉取安全无崩溃
    let invalid_ptr = unsafe { nndesk_session_retain_audio_handle(999_999_999) };
    assert!(invalid_ptr.is_null());
    unsafe { nndesk_audio_release_handle(ptr::null_mut()) };

    let mut sentinel_l = [77.0_f32; 64];
    let mut sentinel_r = [-77.0_f32; 64];
    let null_pulled = unsafe {
        nndesk_audio_pull_f32_planar(
            ptr::null(),
            sentinel_l.as_mut_ptr(),
            sentinel_r.as_mut_ptr(),
            sentinel_l.len(),
        )
    };
    assert_eq!(null_pulled, 0);
    assert!(sentinel_l.iter().all(|&v| v == 0.0));
    assert!(sentinel_r.iter().all(|&v| v == 0.0));

    let engine = Arc::new(SessionMediaEngine::new());
    let raw_handle = register_session_media_engine(&engine) as u64;
    let audio_ptr = unsafe { nndesk_session_retain_audio_handle(raw_handle) };
    assert!(!audio_ptr.is_null());

    // 推入 5 帧（50ms = 2400 帧 > 256 帧栈分块，覆盖多轮栈循环）：左声道正弦波 0.75，右声道全静音 0.0
    let mut stereo_enc = OpusAudioEncoder::new_system_stereo().expect("stereo encoder");
    let mut opus_buf = Vec::new();
    for seq in 1..=5u32 {
        let mut interleaved = Vec::with_capacity(OPUS_FRAME_SAMPLES_PER_CHANNEL * 2);
        for i in 0..OPUS_FRAME_SAMPLES_PER_CHANNEL {
            let t = (seq as usize * OPUS_FRAME_SAMPLES_PER_CHANNEL + i) as f32 / 48_000.0;
            let left = (2.0 * PI * 440.0 * t).sin() * 0.75;
            interleaved.push(left);
            interleaved.push(0.0);
        }
        stereo_enc
            .encode_10ms_frame(&interleaved, &mut opus_buf)
            .expect("encode stereo");
        engine.audio().push_opus_packet(seq, 2, 10, &opus_buf);
    }

    // 请求拉取 3000 帧（大于环形缓冲内的约 1920~2400 帧，同时验证跨 256 栈块拆分与尾部欠载补 0.0）
    let mut out_left = vec![42.0_f32; 3_000];
    let mut out_right = vec![-42.0_f32; 3_000];
    let popped_frames = unsafe {
        nndesk_audio_pull_f32_planar(
            audio_ptr,
            out_left.as_mut_ptr(),
            out_right.as_mut_ptr(),
            3_000,
        )
    };
    assert!(
        (960..3_000).contains(&popped_frames),
        "expected multi-batch popped frames in 960..3000, got {popped_frames}"
    );
    let left_peak = out_left[..popped_frames]
        .iter()
        .map(|v| v.abs())
        .fold(0.0_f32, f32::max);
    let right_peak = out_right[..popped_frames]
        .iter()
        .map(|v| v.abs())
        .fold(0.0_f32, f32::max);
    assert!(
        left_peak > 0.25,
        "left channel must carry 440Hz signal, peak={left_peak}"
    );
    assert!(
        right_peak < 0.08,
        "right channel must remain near silence without channel swap, peak={right_peak}"
    );
    assert!(
        out_left[popped_frames..].iter().all(|&v| v == 0.0)
            && out_right[popped_frames..].iter().all(|&v| v == 0.0),
        "underrun tail must be zero-filled"
    );

    // 验证麦克风 C-ABI 上行编码
    engine.audio().set_mic_enabled(true);
    let mic_pcm: Vec<i16> = (0..480)
        .map(|i| ((2.0 * PI * 320.0 * (i as f32) / 48_000.0).sin() * 14_000.0) as i16)
        .collect();
    let encoded_ok =
        unsafe { nndesk_audio_push_mic_pcm16(audio_ptr, mic_pcm.as_ptr(), mic_pcm.len()) };
    assert!(encoded_ok);
    match engine
        .audio()
        .pop_outbound_mic_datagram()
        .expect("mic packet")
    {
        DatagramPacket::MicAudio { payload, .. } => {
            let mut mono_dec = OpusAudioDecoder::new(1).expect("mono decoder");
            let mut decoded = Vec::new();
            assert_eq!(mono_dec.decode(&payload, &mut decoded).unwrap(), 480);
        }
        other => panic!("unexpected datagram: {other:?}"),
    }

    // 模拟会话先一步注销销毁，而 CoreAudio 线程稍后才拉取最后一帧并调用 release（验证零 UAF）
    unregister_session_media_engine(raw_handle as i64);
    drop(engine);

    let mut tail_l = [5.0_f32; 128];
    let mut tail_r = [5.0_f32; 128];
    let _ = unsafe {
        nndesk_audio_pull_f32_planar(audio_ptr, tail_l.as_mut_ptr(), tail_r.as_mut_ptr(), 128)
    };
    assert!(tail_l.iter().all(|&v| v.is_finite()));
    unsafe { nndesk_audio_release_handle(audio_ptr) };
}

#[test]
fn detached_background_p_frames_skip_idr_storm_and_reattach_triggers_single_decoder_reset() {
    let engine = SessionMediaEngine::new();
    engine.update_stream_params(VideoCodecKind::Hevc, 1920, 1080);
    assert_eq!(engine.sink_generation(), 0);
    assert_eq!(engine.peek_pending_idr(), None);

    // 1. 后台无输出挂载时收到带 VPS/SPS/PPS 的非关键帧与连续 P 帧：仅缓存参数集，绝不返回 InitialSync 风暴
    let bg_params_and_p = [
        0x00, 0x00, 0x00, 0x01, 0x40, 0x01, 0x0C, 0x01, // VPS
        0x00, 0x00, 0x00, 0x01, 0x42, 0x01, 0x01, 0x60, // SPS
        0x00, 0x00, 0x00, 0x01, 0x44, 0x01, 0xC1, 0x73, // PPS
        0x00, 0x00, 0x00, 0x01, 0x02, 0x01, 0xAA, 0xBB, // TRAIL_R (P)
    ];
    for seq in 1..=8u64 {
        let hdr = VideoFrameHeader::new(
            seq,
            seq * 16_666,
            0,
            WireVideoCodec::Hevc,
            FrameFlags::empty(),
            bg_params_and_p.len() as u32,
        );
        let out = engine.push_video_frame(&hdr, &bg_params_and_p);
        assert!(!out.decoded_or_accepted);
        assert_eq!(
            out.need_idr, None,
            "background P frame must not request IDR"
        );
        assert_eq!(engine.peek_pending_idr(), None);
    }

    // 2. 挂载 Sink -> 退后台解绑 -> 后台再收 P 帧 -> 重回前台重新 attach：立即单次触发 DecoderReset
    let sink = Arc::new(common::FrameCollectingSink::default());
    engine.attach_host_video_sink(sink.clone());
    assert_eq!(engine.sink_generation(), 1);
    assert_eq!(engine.take_pending_idr(), Some(IdrReason::DecoderReset));

    engine.detach_host_video_sink();
    assert_eq!(engine.sink_generation(), 2);
    let p_hdr = VideoFrameHeader::new(9, 150_000, 0, WireVideoCodec::Hevc, FrameFlags::empty(), 8);
    let p_out = engine.push_video_frame(&p_hdr, &[0, 0, 0, 1, 0x02, 0x01, 0x11, 0x22]);
    assert_eq!(p_out.need_idr, None);

    engine.attach_host_video_sink(sink.clone());
    assert_eq!(engine.sink_generation(), 3);
    assert_eq!(engine.peek_pending_idr(), Some(IdrReason::DecoderReset));

    // 3. 紧接消费裸 IDR 关键帧时清空 pending_idr 且不再返回冗余 need_idr，同时前置补齐后台缓存的 VPS/SPS/PPS
    let bare_idr = [0x00, 0x00, 0x00, 0x01, 0x26, 0x01, 0xEE, 0xFF];
    let idr_hdr = VideoFrameHeader::new(
        10,
        166_666,
        0,
        WireVideoCodec::Hevc,
        FrameFlags::empty().with(FrameFlags::KEY_FRAME),
        8,
    );
    let idr_out = engine.push_video_frame(&idr_hdr, &bare_idr);
    assert!(idr_out.decoded_or_accepted);
    assert_eq!(
        idr_out.need_idr, None,
        "consumed keyframe must clear pending IDR"
    );
    assert_eq!(engine.peek_pending_idr(), None);
    assert!(
        sink.frames.lock().unwrap()[0]
            .annex_b_data
            .starts_with(&[0, 0, 0, 1, 0x40, 0x01])
    );
}

#[test]
fn trigger_network_reconnect_cancels_previous_pump_token_under_concurrent_reentry() {
    let dir = tempdir().expect("tempdir");
    let rt = MobileCoreRuntime::create(
        MobileRuntimeConfig {
            files_dir: dir.path().join("files").to_string_lossy().into_owned(),
            cache_dir: dir.path().join("cache").to_string_lossy().into_owned(),
            device_name: "iPhone 16 Pro".to_owned(),
            client_os: Some("ios".to_owned()),
        },
        Arc::new(InMemoryKeychainMock::default()),
    )
    .expect("create runtime");

    let (ticket, accepted_count) = common::spawn_loopback_session_host(3);
    let listener = Arc::new(common::NoopSessionListener);
    let req = MobileConnectRequest {
        ticket_or_endpoint: ticket,
        device_id: None,
        direct_addrs: Vec::new(),
        relay_url: None,
        auth_kind: MobileAuthKind::TrustedPeer,
        credential: String::new(),
        initial_interaction_mode: MobileInteractionMode::DirectTouch,
        quality_preset: MobileQualityPreset::Ultra,
        target_fps: 60,
        audio_enabled: true,
        max_screen_fps: 60,
    };

    block_on_current_thread(async {
        let session = Arc::clone(&rt)
            .connect_session(req, listener)
            .await
            .unwrap();
        let gen1_token = session.active_pump_cancel_token().expect("gen1 pump token");
        assert!(!gen1_token.is_cancelled());

        let (r1, r2) = tokio::join!(
            Arc::clone(&session).reconnect(),
            Arc::clone(&session).reconnect()
        );
        assert_eq!(
            r1.expect("reconnect 1").phase,
            MobileSessionPhase::Streaming
        );
        assert_eq!(
            r2.expect("reconnect 2").phase,
            MobileSessionPhase::Streaming
        );
        assert!(
            gen1_token.is_cancelled(),
            "gen1 pump cancel token must be cancelled"
        );

        let latest_token = session
            .active_pump_cancel_token()
            .expect("latest pump token");
        assert!(!latest_token.is_cancelled());
        assert_eq!(accepted_count.load(Ordering::SeqCst), 3);

        Arc::clone(&session)
            .disconnect("test teardown".to_owned())
            .await
            .unwrap();
        assert!(latest_token.is_cancelled());
    });
}

fn block_on_current_thread<F: std::future::Future>(fut: F) -> F::Output {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(fut)
}
