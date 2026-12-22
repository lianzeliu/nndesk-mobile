// @author kongweiguang

import Dispatch
import Foundation
import NnDeskIOSCore

#if canImport(AVFoundation) && canImport(VideoToolbox) && canImport(CoreMedia)
import AVFoundation
import CoreFoundation
import CoreMedia
import CoreVideo
import VideoToolbox
#endif
#if canImport(UIKit)
import QuartzCore
#endif

/// 基于 iOS 17+ `AVSampleBufferVideoRenderer`（`layer.sampleBufferRenderer`）的零拷贝超低延迟硬解引擎。
///
/// 架构根因保障（化解挑刺大坑 #1 与 #3）：
/// 1. 严格通过 `layer.sampleBufferRenderer` 送帧并附加 `kCMSampleAttachmentKey_DisplayImmediately = kCFBooleanTrue`，
///    零废弃图层直接入队调用、零 PTS 排队缓冲延迟；
/// 2. 采用独立 `userInteractive` 串行队列异步消费帧，待处理队列超阈值时主动丢弃旧 P 帧，绝不反压阻塞 Rust QUIC 视频泵；
/// 3. 退后台暂停消费，回前台检查 `status == .failed || requiresFlushToResumeDecoding` 执行保留末帧的 `flush` 并请求即时 IDR。
public final class SampleBufferVideoRendererEngine: VideoRendererEngineProtocol, @unchecked Sendable {
    /// 最大待解码积压深度收敛为 2 帧，消除旧 6 帧队列带来的最高 ~100ms 延迟累积。
    public static let maxPendingQueueDepth: Int = 2

    private let decodeQueue = DispatchQueue(label: "com.nndesk.ios.video-renderer", qos: .userInteractive)
    private let stateLock = NSLock()
    private var pendingFrames: [EncodedVideoFramePacket] = []
    private var drainScheduled: Bool = false
    /// 渲染器背压重试是否已排期，避免重复定时器堆积。
    private var backpressureRetryScheduled: Bool = false
    private var isSuspended: Bool = false
    private var awaitingKeyframe: Bool = true
    private var countRendered: UInt64 = 0
    private var converter = AnnexBNalConverter()
    private var keyframeRequestHandler: (@Sendable () -> Void)?
    private var dimensionsChangeHandler: (@Sendable (Int32, Int32) -> Void)?
    private var renderedFrameHandler: RenderedVideoFrameHandler?
    /// 真实 enqueue 与显示确认之间的身份队列；与待解码 `pendingFrames` 严格分离。
    private var presentationTracker = PresentationProgressTracker()
    private var presentationCallbacksEnabled = false
    ///  enqueue 与身份暂存之间的短暂围栏，避免显示回调抢先消费尚未登记的帧。
    private var presentationSubmissionInFlight = false
    #if canImport(UIKit)
    private var presentationDisplayLink: CADisplayLink?
    private var presentationDisplayLinkProxy: PresentationDisplayLinkProxy?
    #endif
    private var lastReportedDimensions: (width: Int32, height: Int32) = (0, 0)
    private var lastKeyframeRequestUptime: TimeInterval = 0
    private static let keyframeRequestThrottleSec: TimeInterval = 0.35
    /// 等关键帧期间的周期重发排期（代次防 reset/detach 后旧定时器误发）。
    private var keyframeRetryScheduled: Bool = false
    private var keyframeRetryGeneration: UInt64 = 0

    #if DEBUG
    /// 最近一次在任意平台（含 Linux 测试）成功转换出的 AVCC/HVCC 结果摘要，仅在 Debug 构建下保留，避免 Release 长期滞留整帧视频载荷。
    private var latestConvertedOutput: AnnexBConversionOutput?
    #endif

    #if canImport(AVFoundation) && canImport(VideoToolbox) && canImport(CoreMedia)
    private var videoRenderer: AVSampleBufferVideoRenderer?
    private weak var boundLayer: AVSampleBufferDisplayLayer?
    private var currentFormatDescription: CMVideoFormatDescription?
    /// 保留上一显示缓冲，防止地址复用把“仍显示旧帧”误判为新呈现。
    private var lastDisplayedPixelBuffer: CVPixelBuffer?
    #endif

    public init() {}

    public var renderedFrameCount: UInt64 {
        stateLock.lock()
        defer { stateLock.unlock() }
        return countRendered
    }

    public var lastConversionSnapshot: AnnexBConversionOutput? {
        #if DEBUG
        stateLock.lock()
        defer { stateLock.unlock() }
        return latestConvertedOutput
        #else
        return nil
        #endif
    }

    /// 注册渲染器需要新关键帧（队列溢出丢 P 帧或解码层进入 `.failed` / `requiresFlushToResumeDecoding`）时的回调。
    public func setKeyframeRequestHandler(_ handler: (@Sendable () -> Void)?) {
        stateLock.lock()
        keyframeRequestHandler = handler
        stateLock.unlock()
        if handler != nil {
            scheduleKeyframeRetryIfNeeded()
        }
    }

    /// awaitingKeyframe 期间周期重发 IDR 请求，直到关键帧真正受理；
    /// 单次请求丢失/被节流时不再永久冻屏等下一帧触发。
    private func scheduleKeyframeRetryIfNeeded() {
        stateLock.lock()
        guard awaitingKeyframe, !isSuspended, keyframeRequestHandler != nil,
              !keyframeRetryScheduled
        else {
            stateLock.unlock()
            return
        }
        keyframeRetryScheduled = true
        let generation = keyframeRetryGeneration
        stateLock.unlock()
        decodeQueue.asyncAfter(deadline: .now() + 0.4) { [weak self] in
            guard let self else { return }
            self.stateLock.lock()
            self.keyframeRetryScheduled = false
            let stillWaiting = self.awaitingKeyframe && !self.isSuspended
                && generation == self.keyframeRetryGeneration
            self.stateLock.unlock()
            guard stillWaiting else { return }
            self.notifyKeyframeNeeded()
            self.scheduleKeyframeRetryIfNeeded()
        }
    }

    private func cancelKeyframeRetry() {
        stateLock.lock()
        keyframeRetryGeneration &+= 1
        keyframeRetryScheduled = false
        stateLock.unlock()
    }

    /// 注册 `CMVideoFormatDescription` 重建/更新时从 SPS/VPS 提取出真实像素宽高的回调。
    public func setDecodedDimensionsChangeHandler(_ handler: (@Sendable (Int32, Int32) -> Void)?) {
        let cachedDims: (width: Int32, height: Int32)
        stateLock.lock()
        dimensionsChangeHandler = handler
        cachedDims = lastReportedDimensions
        stateLock.unlock()
        if cachedDims.width > 0 && cachedDims.height > 0 {
            handler?(cachedDims.width, cachedDims.height)
        }
    }

    /// 注册真正显示进度确认后的帧回执；enqueue 成功本身不会触发，也不在锁内跨模块调用。
    public func setRenderedFrameHandler(_ handler: RenderedVideoFrameHandler?) {
        stateLock.lock()
        renderedFrameHandler = handler
        if handler == nil {
            //  teardown 时使待确认身份失效；显示链接可由 reset 后的同视图继续复用。
            presentationSubmissionInFlight = false
            presentationTracker.invalidate()
            #if canImport(AVFoundation) && canImport(VideoToolbox) && canImport(CoreMedia)
            lastDisplayedPixelBuffer = nil
            #endif
        } else {
            // reset 后同视图重新注册 handler 时重新开放显示确认，不影响视频 enqueue。
            #if canImport(AVFoundation) && canImport(VideoToolbox) && canImport(CoreMedia)
            presentationCallbacksEnabled = videoRenderer != nil && !isSuspended
            #endif
        }
        stateLock.unlock()
    }

    /// 最近一次从 `CMVideoFormatDescription` 解析出的编码像素尺寸（供单元测试与视口核验）。
    public var latestDecodedDimensions: (width: Int32, height: Int32) {
        stateLock.lock()
        defer { stateLock.unlock() }
        return lastReportedDimensions
    }

    /// 节流通知上层请求远端立即补发 IDR 关键帧，根除渲染器丢帧或失效后永久冻屏。
    private func notifyKeyframeNeeded() {
        let now = ProcessInfo.processInfo.systemUptime
        let handler: (@Sendable () -> Void)?
        stateLock.lock()
        if now - lastKeyframeRequestUptime >= Self.keyframeRequestThrottleSec {
            lastKeyframeRequestUptime = now
            handler = keyframeRequestHandler
        } else {
            handler = nil
        }
        stateLock.unlock()
        handler?()
        scheduleKeyframeRetryIfNeeded()
    }

    #if canImport(AVFoundation) && canImport(VideoToolbox) && canImport(CoreMedia)
    /// 绑定 UIKit `AVSampleBufferDisplayLayer`，提取其现代 `sampleBufferRenderer` 单路径渲染管线。
    /// iOS 17/18 SDK 中 `AVSampleBufferDisplayLayer` 隔离于 `@MainActor`，此处显式对齐主线程隔离契约。
    @MainActor
    public func attachDisplayLayer(_ layer: AVSampleBufferDisplayLayer) {
        layer.videoGravity = .resizeAspect
        let renderer = layer.sampleBufferRenderer
        stateLock.lock()
        presentationCallbacksEnabled = false
        presentationSubmissionInFlight = false
        presentationTracker.invalidate()
        lastDisplayedPixelBuffer = nil
        boundLayer = layer
        videoRenderer = renderer
        presentationCallbacksEnabled = true
        awaitingKeyframe = true
        stateLock.unlock()
        stopPresentationDisplayLink()
        startPresentationDisplayLink()

        if renderer.status == .failed || renderer.requiresFlushToResumeDecoding {
            invalidatePresentationProgress()
            renderer.flush(removingDisplayedImage: false, completionHandler: nil)
            stateLock.lock()
            if videoRenderer === renderer,
               renderer.status != .failed,
               !renderer.requiresFlushToResumeDecoding
            {
                presentationCallbacksEnabled = true
            }
            stateLock.unlock()
        }
    }

    /// 解绑指定或当前挂载的显示图层（视图销毁时安全释放引用）。
    @MainActor
    public func detachDisplayLayer(_ layer: AVSampleBufferDisplayLayer? = nil) {
        stateLock.lock()
        if let layer, boundLayer !== layer {
            stateLock.unlock()
            return
        }
        let oldRenderer = videoRenderer
        keyframeRetryGeneration &+= 1
        keyframeRetryScheduled = false
        boundLayer = nil
        videoRenderer = nil
        pendingFrames.removeAll(keepingCapacity: true)
        presentationCallbacksEnabled = false
        presentationSubmissionInFlight = false
        presentationTracker.invalidate()
        lastDisplayedPixelBuffer = nil
        awaitingKeyframe = true
        stateLock.unlock()
        stopPresentationDisplayLink()

        // 先使代次失效再 flush，flush 期间的旧显示回调不能再提交 Ownership。
        oldRenderer?.flush(removingDisplayedImage: false, completionHandler: nil)
    }
    #endif

    /// 非阻塞入队编码视频帧（由 Rust 锁外回调线程直接调用）。
    public func enqueueEncodedFrame(_ frame: EncodedVideoFramePacket) {
        var shouldSchedule = false
        var shouldRequestIdr = false
        stateLock.lock()
        if isSuspended {
            stateLock.unlock()
            return
        }

        if frame.isKeyframe && pendingFrames.count >= Self.maxPendingQueueDepth {
            // 积压态收到最新关键帧：直接清空过期旧包，零延迟追赶实时画面。
            pendingFrames.removeAll(keepingCapacity: true)
        } else if pendingFrames.count >= Self.maxPendingQueueDepth {
            // 优先剔除最早的一帧非关键帧；若全为关键帧则移除队首并标记重等关键帧。
            if let dropIdx = pendingFrames.firstIndex(where: { !$0.isKeyframe }) {
                pendingFrames.remove(at: dropIdx)
                awaitingKeyframe = true
                shouldRequestIdr = true
            } else {
                pendingFrames.removeFirst()
            }
        }

        pendingFrames.append(frame)
        // 背压 8ms 退避期间新帧不得立即排 drain 绕过退避；
        // 退避定时器到期会统一 drain 队首。
        if !drainScheduled && !backpressureRetryScheduled {
            drainScheduled = true
            shouldSchedule = true
        }
        stateLock.unlock()

        if shouldRequestIdr {
            notifyKeyframeNeeded()
        }
        if shouldSchedule {
            decodeQueue.async { [weak self] in
                self?.drainPendingFramesOnSerialQueue()
            }
        }
    }

    /// 退至后台时清空积压并暂停接收，避免后台触发 `kVTInvalidSessionErr (-12903)`。
    public func suspendForBackground() {
        cancelKeyframeRetry()
        stateLock.lock()
        isSuspended = true
        presentationCallbacksEnabled = false
        presentationSubmissionInFlight = false
        awaitingKeyframe = true
        pendingFrames.removeAll(keepingCapacity: true)
        presentationTracker.invalidate()
        #if canImport(AVFoundation) && canImport(VideoToolbox) && canImport(CoreMedia)
        lastDisplayedPixelBuffer = nil
        #endif
        stateLock.unlock()
    }

    /// 重回活跃态时检查硬件渲染器失效标志：
    /// - 若曾因 `.background` 挂起或硬件渲染器处于 `.failed / requiresFlushToResumeDecoding`，保留末帧 `flush` 并返回 `true` 请求 IDR；
    /// - 若仅从 `.inactive`（通知栏/iPad 分屏失焦）返回且渲染管线健康不断流，不丢弃在途 P 帧并返回 `false`。
    public func prepareForForegroundResume() -> Bool {
        #if canImport(AVFoundation) && canImport(VideoToolbox) && canImport(CoreMedia)
        let activeRenderer: AVSampleBufferVideoRenderer?
        #endif
        stateLock.lock()
        let wasSuspended = isSuspended
        isSuspended = false
        #if canImport(AVFoundation) && canImport(VideoToolbox) && canImport(CoreMedia)
        activeRenderer = videoRenderer
        #endif
        stateLock.unlock()

        var rendererFailed = false
        #if canImport(AVFoundation) && canImport(VideoToolbox) && canImport(CoreMedia)
        if let renderer = activeRenderer,
           renderer.status == .failed || renderer.requiresFlushToResumeDecoding
        {
            rendererFailed = true
            invalidatePresentationProgress()
            renderer.flush(removingDisplayedImage: false, completionHandler: nil)
        }
        #endif

        // 健康渲染器在回前台后重新开放显示回执；失败或已解绑时保持关闭。
        stateLock.lock()
        #if canImport(AVFoundation) && canImport(VideoToolbox) && canImport(CoreMedia)
        if let activeRenderer,
           videoRenderer === activeRenderer,
           activeRenderer.status != .failed,
           !activeRenderer.requiresFlushToResumeDecoding
        {
            presentationCallbacksEnabled = !isSuspended
        } else {
            presentationCallbacksEnabled = false
        }
        #else
        presentationCallbacksEnabled = false
        #endif
        stateLock.unlock()

        let needsKeyframe = wasSuspended || rendererFailed
        if needsKeyframe {
            stateLock.lock()
            awaitingKeyframe = true
            stateLock.unlock()
            scheduleKeyframeRetryIfNeeded()
        }
        return needsKeyframe
    }

    /// 会话断开或切换设备时重置全部解码上下文与参数集缓存。
    public func reset() {
        cancelKeyframeRetry()
        stateLock.lock()
        isSuspended = false
        presentationCallbacksEnabled = false
        presentationSubmissionInFlight = false
        awaitingKeyframe = true
        pendingFrames.removeAll(keepingCapacity: false)
        presentationTracker.invalidate()
        #if canImport(AVFoundation) && canImport(VideoToolbox) && canImport(CoreMedia)
        lastDisplayedPixelBuffer = nil
        #endif
        renderedFrameHandler = nil
        countRendered = 0
        lastReportedDimensions = (0, 0)
        #if DEBUG
        latestConvertedOutput = nil
        #endif
        #if canImport(AVFoundation) && canImport(VideoToolbox) && canImport(CoreMedia)
        let renderer = videoRenderer
        let oldLayer = boundLayer
        currentFormatDescription = nil
        #endif
        stateLock.unlock()

        #if canImport(AVFoundation) && canImport(VideoToolbox) && canImport(CoreMedia)
        // flushAndRemoveImage 与 renderer.flush 共用同一代次失效屏障，旧 pending 身份绝不回执。
        if let oldLayer {
            oldLayer.flushAndRemoveImage()
        } else {
            renderer?.flush(removingDisplayedImage: true, completionHandler: nil)
        }
        #endif
        decodeQueue.async { [weak self] in
            self?.converter.reset()
        }
    }

    // MARK: - 串行队列转换与零拷贝 `CMSampleBuffer` 组装

    private func drainPendingFramesOnSerialQueue() {
        while true {
            stateLock.lock()
            if isSuspended || pendingFrames.isEmpty {
                drainScheduled = false
                stateLock.unlock()
                return
            }
            let frame = pendingFrames.removeFirst()
            let mustBeKeyframe = awaitingKeyframe
            stateLock.unlock()

            if mustBeKeyframe && !frame.isKeyframe {
                notifyKeyframeNeeded()
                continue
            }

            guard let converted = converter.convertFrame(annexBData: frame.annexBData, codec: frame.codec) else {
                continue
            }

            if mustBeKeyframe && !converted.containsKeyframeNal && !frame.isKeyframe {
                continue
            }

            #if canImport(AVFoundation) && canImport(VideoToolbox) && canImport(CoreMedia)
            let submission = submitConvertedFrameToAppleRenderer(frame: frame, converted: converted)
            if submission.backpressure {
                // 渲染器队列满是正常背压、不是解码失败：帧放回队首稍后重试，
                // 绝不置 awaitingKeyframe 等关键帧（旧实现每逢突发就断流数秒等 IDR）。
                stateLock.lock()
                if !isSuspended {
                    pendingFrames.insert(frame, at: 0)
                }
                let shouldScheduleRetry = !backpressureRetryScheduled && !isSuspended
                if shouldScheduleRetry {
                    backpressureRetryScheduled = true
                }
                drainScheduled = false
                stateLock.unlock()
                if shouldScheduleRetry {
                    decodeQueue.asyncAfter(deadline: .now() + 0.008) { [weak self] in
                        guard let self else { return }
                        self.stateLock.lock()
                        self.backpressureRetryScheduled = false
                        let shouldDrain = !self.drainScheduled && !self.pendingFrames.isEmpty && !self.isSuspended
                        if shouldDrain {
                            self.drainScheduled = true
                        }
                        self.stateLock.unlock()
                        if shouldDrain {
                            self.drainPendingFramesOnSerialQueue()
                        }
                    }
                }
                return
            }
            stateLock.lock()
            #if DEBUG
            latestConvertedOutput = converted
            #endif
            presentationSubmissionInFlight = false
            if submission.accepted {
                // 只有关键帧受理才能清等待态：背压/积压期间 awaiting 被
                // 置位后，旧 P 帧受理不得误清（参考链已断，仍须等 IDR）。
                if frame.isKeyframe || converted.containsKeyframeNal {
                    awaitingKeyframe = false
                }
                countRendered += 1
                // enqueue 只暂存身份；detach/flush 已换代时连暂存都不允许。
                if submission.enqueued,
                   presentationCallbacksEnabled,
                   submission.presentationGeneration == presentationTracker.generation
                {
                    presentationTracker.enqueue(
                        frame: frame,
                        enqueuedUptimeUs: Self.uptimeMicroseconds(ProcessInfo.processInfo.systemUptime)
                    )
                }
            } else {
                // 当前代次的真实提交失败要丢弃待确认身份；旧代次失败不能清空新队列。
                if submission.presentationGeneration == presentationTracker.generation {
                    presentationTracker.invalidate()
                }
                awaitingKeyframe = true
            }
            stateLock.unlock()
            // renderedFrameHandler 只在后续显示进度确认中调用，绝不在此处按 enqueue 成功回执。
            if !submission.accepted {
                notifyKeyframeNeeded()
            }
            #else
            // Linux/无头转换仅用于编解码测试，不是平台呈现信号，绝不触发 renderedFrameHandler。
            var dimCallback: (@Sendable (Int32, Int32) -> Void)?
            let w32 = Int32(clamping: frame.width)
            let h32 = Int32(clamping: frame.height)
            stateLock.lock()
            #if DEBUG
            latestConvertedOutput = converted
            #endif
            awaitingKeyframe = false
            countRendered += 1
            if converted.formatDescriptionChanged, w32 > 0, h32 > 0 {
                lastReportedDimensions = (w32, h32)
                dimCallback = dimensionsChangeHandler
            }
            stateLock.unlock()
            if w32 > 0 && h32 > 0 {
                dimCallback?(w32, h32)
            }
            #endif
        }
    }

    /// 失效并返回新代次；调用方必须在平台 flush 前执行，旧显示回调由此失效。
    @discardableResult
    private func invalidatePresentationProgress() -> UInt64 {
        stateLock.lock()
        presentationCallbacksEnabled = false
        presentationSubmissionInFlight = false
        presentationTracker.invalidate()
        #if canImport(AVFoundation) && canImport(VideoToolbox) && canImport(CoreMedia)
        lastDisplayedPixelBuffer = nil
        #endif
        let generation = presentationTracker.generation
        stateLock.unlock()
        return generation
    }

    /// 将 DisplayLink／ProcessInfo 的秒级单调时间转换为微秒，异常时间不产生呈现进度。
    private static func uptimeMicroseconds(_ seconds: TimeInterval) -> UInt64 {
        guard seconds.isFinite, seconds > 0 else { return 0 }
        let scaled = seconds * 1_000_000
        guard scaled < Double(UInt64.max) else { return UInt64.max }
        return UInt64(scaled.rounded())
    }

    /// DisplayLink 的真实显示帧进度才会走这里；enqueue、转换和无头构造均不调用。
    public func acknowledgePresentation(at displayTimestamp: TimeInterval) {
        let presentedUptimeUs = Self.uptimeMicroseconds(displayTimestamp)
        stateLock.lock()
        guard presentationCallbacksEnabled, !isSuspended, renderedFrameHandler != nil else {
            stateLock.unlock()
            return
        }
        stateLock.unlock()

        #if canImport(AVFoundation) && canImport(VideoToolbox) && canImport(CoreMedia)
        // 没有真实显示输出进度时，连 tracker 的时间水位都不得推进。
        guard let observation = displayedOutputObservation(
            displayUptimeUs: presentedUptimeUs
        ) else { return }
        #else
        let observation = PresentationOutputObservation(
            cutoffUptimeUs: presentedUptimeUs,
            coalesceEligible: false
        )
        #endif

        stateLock.lock()
        guard presentationCallbacksEnabled, !isSuspended, renderedFrameHandler != nil else {
            stateLock.unlock()
            return
        }
        let acknowledged = presentationTracker.acknowledge(
            presentedUptimeUs: observation.cutoffUptimeUs,
            coalescing: observation.coalesceEligible
        )
        let callbackGeneration = presentationTracker.generation
        stateLock.unlock()

        for frame in acknowledged {
            // 回调前再次检查代次与使能位，reset/detach 竞态宁可丢回执也不发旧帧。
            stateLock.lock()
            let isCurrent = presentationCallbacksEnabled
                && presentationTracker.generation == callbackGeneration
                && frame.rendererGeneration == callbackGeneration
            let handler: RenderedVideoFrameHandler? = isCurrent ? renderedFrameHandler : nil
            stateLock.unlock()
            handler?(frame.displayId, frame.frameSeq, frame.connectionGeneration)
        }
    }

    #if canImport(AVFoundation) && canImport(VideoToolbox) && canImport(CoreMedia)
    /// 返回本次真实输出观察；强显示缓冲信号允许合并，旧系统回退保持保守单帧确认。
    private func displayedOutputObservation(displayUptimeUs: UInt64) -> PresentationOutputObservation? {
        stateLock.lock()
        if presentationSubmissionInFlight {
            stateLock.unlock()
            return nil
        }
        let renderer = videoRenderer
        let layer = boundLayer
        let outputGeneration = presentationTracker.generation
        stateLock.unlock()
        guard let renderer else { return nil }
        if renderer.status == .failed || renderer.requiresFlushToResumeDecoding {
            _ = invalidatePresentationProgress()
            return nil
        }

        if #available(iOS 17.4, macOS 14.4, *) {
            guard let displayed = renderer.displayedPixelBuffer() else { return nil }
            let observedUptimeUs = Self.uptimeMicroseconds(ProcessInfo.processInfo.systemUptime)
            let currentAddress = Unmanaged.passUnretained(displayed).toOpaque()
            stateLock.lock()
            // 读显示缓冲期间若有新的 enqueue／换代，本次旧采样不得确认任何帧。
            guard !presentationSubmissionInFlight,
                  presentationCallbacksEnabled,
                  presentationTracker.generation == outputGeneration
            else {
                stateLock.unlock()
                return nil
            }
            let previousAddress = lastDisplayedPixelBuffer.map { buffer in
                Unmanaged.passUnretained(buffer).toOpaque()
            }
            let progressed = previousAddress != currentAddress
            // 保留上一缓冲，确保旧地址不会在比较前被解码器池复用。
            lastDisplayedPixelBuffer = displayed
            stateLock.unlock()
            guard progressed else { return nil }
            return PresentationOutputObservation(
                cutoffUptimeUs: min(displayUptimeUs, observedUptimeUs),
                coalesceEligible: true
            )
        }

        // 17.0~17.3 没有 displayedPixelBuffer()，仅能检查渲染器健康与未挂起；仍需 DisplayLink 时间门限。
        stateLock.lock()
        let isCurrent = !presentationSubmissionInFlight
            && presentationCallbacksEnabled
            && presentationTracker.generation == outputGeneration
        stateLock.unlock()
        guard isCurrent,
              let layer,
              layer.sampleBufferRenderer.status != .failed,
              !layer.sampleBufferRenderer.requiresFlushToResumeDecoding
        else { return nil }
        let observedUptimeUs = Self.uptimeMicroseconds(ProcessInfo.processInfo.systemUptime)
        return PresentationOutputObservation(
            cutoffUptimeUs: min(displayUptimeUs, observedUptimeUs),
            coalesceEligible: false
        )
    }
    #endif

    #if canImport(UIKit)
    /// 在主 RunLoop 注册显示帧源；target 使用弱引用代理，避免 DisplayLink 保留引擎。
    private func startPresentationDisplayLink() {
        guard Thread.isMainThread else {
            DispatchQueue.main.async { [weak self] in self?.startPresentationDisplayLink() }
            return
        }
        stopPresentationDisplayLink()
        let proxy = PresentationDisplayLinkProxy(engine: self)
        let link = CADisplayLink(
            target: proxy,
            selector: #selector(PresentationDisplayLinkProxy.tick(_:))
        )
        stateLock.lock()
        presentationDisplayLinkProxy = proxy
        presentationDisplayLink = link
        stateLock.unlock()
        link.add(to: .main, forMode: .common)
    }

    /// 同步摘除显示帧源；代次失效由调用方在同一生命周期路径中完成。
    private func stopPresentationDisplayLink() {
        stateLock.lock()
        let link = presentationDisplayLink
        presentationDisplayLink = nil
        presentationDisplayLinkProxy = nil
        stateLock.unlock()
        link?.invalidate()
    }
    #else
    private func startPresentationDisplayLink() {}
    private func stopPresentationDisplayLink() {}
    #endif

    #if canImport(AVFoundation) && canImport(VideoToolbox) && canImport(CoreMedia)
    /// `accepted` 保留解码健康语义；`enqueued` 只允许暂存待呈现身份，绝不是显示回执。
    private func submitConvertedFrameToAppleRenderer(
        frame: EncodedVideoFramePacket,
        converted: AnnexBConversionOutput
    ) -> (accepted: Bool, enqueued: Bool, presentationGeneration: UInt64, backpressure: Bool) {
        stateLock.lock()
        let activeRenderer = videoRenderer
        var presentationGeneration = presentationTracker.generation
        var formatDesc = currentFormatDescription
        stateLock.unlock()

        if converted.formatDescriptionChanged || formatDesc == nil {
            guard let rebuilt = Self.createVideoFormatDescription(from: converted.parameterSets) else {
                return (accepted: false, enqueued: false, presentationGeneration: presentationGeneration, backpressure: false)
            }
            formatDesc = rebuilt
            let dims = CMVideoFormatDescriptionGetDimensions(rebuilt)
            var dimCallback: (@Sendable (Int32, Int32) -> Void)?
            stateLock.lock()
            currentFormatDescription = rebuilt
            if dims.width > 0 && dims.height > 0 {
                lastReportedDimensions = (dims.width, dims.height)
                dimCallback = dimensionsChangeHandler
            }
            stateLock.unlock()
            if dims.width > 0 && dims.height > 0 {
                dimCallback?(dims.width, dims.height)
            }
        }

        guard let validFormat = formatDesc,
              let sampleBuffer = Self.makeImmediateSampleBuffer(
                  avccOrHvccPayload: converted.lengthPrefixedPayload,
                  formatDescription: validFormat,
                  timestampUs: frame.timestampUs,
                  isSyncFrame: converted.containsKeyframeNal || frame.isKeyframe
              )
        else {
            return (accepted: false, enqueued: false, presentationGeneration: presentationGeneration, backpressure: false)
        }

        // 无头单测可继续验证样例构造，但没有实际输出，绝不能冒充呈现回执。
        guard let renderer = activeRenderer else {
            return (accepted: true, enqueued: false, presentationGeneration: presentationGeneration, backpressure: false)
        }

        if renderer.status == .failed || renderer.requiresFlushToResumeDecoding {
            presentationGeneration = invalidatePresentationProgress()
            renderer.flush(removingDisplayedImage: false, completionHandler: nil)
            // flush 后只允许当前关键帧继续，且必须重新获得当前代次与回调使能位。
            let isSync = converted.containsKeyframeNal || frame.isKeyframe
            guard isSync, renderer.status != .failed, renderer.isReadyForMoreMediaData else {
                return (accepted: false, enqueued: false, presentationGeneration: presentationGeneration, backpressure: false)
            }
            stateLock.lock()
            presentationCallbacksEnabled = videoRenderer === renderer
                && renderer.status != .failed
                && !renderer.requiresFlushToResumeDecoding
            presentationGeneration = presentationTracker.generation
            stateLock.unlock()
        }
        guard renderer.isReadyForMoreMediaData else {
            return (accepted: false, enqueued: false, presentationGeneration: presentationGeneration, backpressure: true)
        }
        stateLock.lock()
        let generationIsCurrent = presentationCallbacksEnabled
            && presentationTracker.generation == presentationGeneration
            && videoRenderer === renderer
        if generationIsCurrent {
            // 在 enqueue 前打开围栏；drain 登记身份后才允许显示轮询继续。
            presentationSubmissionInFlight = true
        }
        stateLock.unlock()
        guard generationIsCurrent else {
            return (accepted: false, enqueued: false, presentationGeneration: presentationGeneration, backpressure: false)
        }
        renderer.enqueue(sampleBuffer)
        let accepted = renderer.status != .failed
        if !accepted {
            _ = invalidatePresentationProgress()
        }
        // 即使 accepted，也只返回 enqueued；真正的 emitted 由 acknowledgePresentation 决定。
        return (accepted: accepted, enqueued: accepted, presentationGeneration: presentationGeneration, backpressure: false)
    }
    #endif
}

#if canImport(UIKit)
/// CADisplayLink 的弱引用转发代理，tick 时间戳是显示帧单调时钟，不是解码器受理时间。
private final class PresentationDisplayLinkProxy: NSObject {
    private weak var engine: SampleBufferVideoRendererEngine?

    init(engine: SampleBufferVideoRendererEngine) {
        self.engine = engine
    }

    @objc func tick(_ link: CADisplayLink) {
        engine?.acknowledgePresentation(at: link.timestamp)
    }
}
#endif
