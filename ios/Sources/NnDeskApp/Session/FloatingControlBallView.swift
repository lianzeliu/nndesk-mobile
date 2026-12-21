// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import Foundation
import NnDeskIOSCore
import SwiftUI

/// 横屏沉浸式远控贴边磁吸悬浮球（`FloatingControlBallView`）：
/// - 活跃态展示 `[NN 矢量徽标 · ● XXms]` 一体化信号微胶囊；
/// - 连续 `3000ms` 无触碰自动收拢为紧凑圆球、降透至 `0.42` 并向吸附边微收 `10pt`；
/// - `观看模式`（`viewOnly`）自动将徽标切换为高辨识度琥珀安全锁；
/// - 控制中心或会话内工具抽屉展开时自动隐藏，彻底根除抽屉半透明背景透底重影。
@MainActor
public struct FloatingControlBallView: View {
    @Environment(\.nnDeskColors) private var colors
    @Environment(\.nnDeskMetrics) private var metrics
    @Environment(\.nnDeskMotion) private var motion

    @Bindable public var store: RemoteSessionStore
    public let containerSize: CGSize
    public let safeAreaInsets: EdgeInsets
    public let hiddenByOverlay: Bool
    public let onTapOpenControlCenter: () -> Void

    @State private var isDragging: Bool = false
    @State private var dragStartOrigin: CGPoint?
    @State private var dragStartedIdle: Bool = false
    @State private var dragPosition: CGPoint = .zero
    @State private var measuredPillWidth: CGFloat = 94.0
    @State private var idleRevision: Int = 0

    public init(
        store: RemoteSessionStore,
        containerSize: CGSize,
        safeAreaInsets: EdgeInsets,
        hiddenByOverlay: Bool,
        onTapOpenControlCenter: @escaping () -> Void
    ) {
        self.store = store
        self.containerSize = containerSize
        self.safeAreaInsets = safeAreaInsets
        self.hiddenByOverlay = hiddenByOverlay
        self.onTapOpenControlCenter = onTapOpenControlCenter
    }

    private var shouldHide: Bool {
        hiddenByOverlay || store.activeDrawer != .none || containerSize.width <= 1 || containerSize.height <= 1
    }

    private var showLatencyTail: Bool {
        !store.floatingBallIdle && !dragStartedIdle && store.snapshot.phase == .streaming
    }

    private var linkDotColor: Color {
        let phase = store.snapshot.phase
        let tel = store.snapshot.telemetry
        if phase == .reconnecting || phase == .failed {
            return colors.danger
        }
        if tel.pathKind == .relay || tel.rttMs >= 100 {
            return colors.warning
        }
        if tel.pathKind.isDirectP2P {
            return colors.successDot
        }
        return colors.warning
    }

    public var body: some View {
        if !shouldHide {
            ballContent
                .task(id: idleRevision) {
                    guard !isDragging else { return }
                    let delayNs = UInt64(NnDeskMetricsTokens.controlBallIdleDelayMs) * 1_000_000
                    do {
                        try await Task.sleep(nanoseconds: delayNs)
                        guard !Task.isCancelled, !isDragging else { return }
                        store.markFloatingBallIdle()
                    } catch {
                        // 交互刷新取消旧闲置计时器
                    }
                }
        }
    }

    private var ballContent: some View {
        let minTouch = CGFloat(metrics.minTouchTarget)
        let activePillWidth = max(measuredPillWidth, minTouch)
        let hitWidth = showLatencyTail ? activePillWidth : minTouch
        let hitHeight = minTouch
        let minX = max(safeAreaInsets.leading + 6, 8)
        let maxX = max(containerSize.width - max(safeAreaInsets.trailing + 6, 8) - hitWidth, minX)
        let minY = max(safeAreaInsets.top + 8, 10)
        let maxY = max(containerSize.height - max(safeAreaInsets.bottom + 8, 10) - hitHeight, minY)

        let clampedRatio = min(max(store.floatingBallVerticalRatio, 0.05), 0.92)
        let dockedX = store.floatingBallOnRightEdge ? maxX : minX
        let dockedY = minY + (maxY - minY) * CGFloat(clampedRatio)

        let tuckShift: CGFloat = {
            guard store.floatingBallIdle, !isDragging else { return 0 }
            let mag = CGFloat(metrics.controlBallIdleRetractOffset)
            return store.floatingBallOnRightEdge ? mag : -mag
        }()

        let activeOriginX = isDragging ? dragPosition.x : (dockedX + tuckShift)
        let activeOriginY = isDragging ? dragPosition.y : dockedY
        let opacityValue = (store.floatingBallIdle && !isDragging)
            ? metrics.controlBallIdleOpacity
            : metrics.controlBallActiveOpacity

        return ZStack(alignment: .bottomTrailing) {
            HStack(spacing: 6) {
                if store.snapshot.interactionMode == .viewOnly {
                    amberViewOnlyLockBadge
                } else {
                    NnDesk2BLogoCanvas(size: 28)
                }

                if showLatencyTail {
                    HStack(spacing: 4) {
                        Circle()
                            .fill(linkDotColor)
                            .frame(width: 6.5, height: 6.5)

                        Text("\(max(store.snapshot.telemetry.rttMs, 1))ms")
                            .font(.system(size: CGFloat(metrics.monoXs), weight: .semibold, design: .monospaced))
                            .monospacedDigit()
                            .foregroundStyle(colors.controlBallForeground)
                            .lineLimit(1)
                    }
                    .transition(.opacity)
                }
            }
            .padding(.leading, 6)
            .padding(.trailing, showLatencyTail ? 10 : 6)
            .frame(height: 40)
            .background(
                Capsule(style: .continuous)
                    .fill(colors.controlBallSurface)
            )
            .overlay(
                Capsule(style: .continuous)
                    .strokeBorder(colors.controlBallBorder, lineWidth: CGFloat(metrics.hairline))
            )

            if !showLatencyTail {
                Circle()
                    .fill(linkDotColor)
                    .frame(width: 8.5, height: 8.5)
                    .overlay(
                        Circle()
                            .strokeBorder(colors.videoCanvasBackdrop, lineWidth: 1)
                    )
                    .padding(2)
            }
        }
        .background(
            GeometryReader { proxy in
                NnDeskPalette.clear
                    .onAppear {
                        if showLatencyTail && proxy.size.width > 0 {
                            measuredPillWidth = proxy.size.width
                        }
                    }
                    .onChange(of: proxy.size.width) { _, nextW in
                        if showLatencyTail && nextW > 0 {
                            measuredPillWidth = nextW
                        }
                    }
            }
        )
        .frame(width: hitWidth, height: hitHeight)
        .contentShape(Rectangle())
        .opacity(opacityValue)
        .position(
            x: activeOriginX + hitWidth * 0.5,
            y: activeOriginY + hitHeight * 0.5
        )
        .animation(isDragging ? nil : motion.transitionAnimation, value: activeOriginX)
        .animation(isDragging ? nil : motion.transitionAnimation, value: activeOriginY)
        .animation(motion.transitionAnimation, value: store.floatingBallIdle)
        .onTapGesture {
            store.touchFloatingBall()
            idleRevision &+= 1
            store.releaseAllModifiersAndLocks()
            onTapOpenControlCenter()
        }
        .gesture(
            DragGesture(minimumDistance: 4, coordinateSpace: .named("sessionUpperViewport"))
                .onChanged { value in
                    if !isDragging {
                        // 起拖瞬间锁定起始原点并保持胶囊宽度至松手，根治右侧闲置球展开（44pt -> 94pt）时 dockedX 突变 -50pt 跳帧。
                        dragStartedIdle = store.floatingBallIdle
                        let lockedOrigin = CGPoint(x: min(max(dockedX + tuckShift, minX), maxX), y: dockedY)
                        dragStartOrigin = lockedOrigin
                        dragPosition = lockedOrigin
                        isDragging = true
                    }
                    let origin = dragStartOrigin ?? CGPoint(x: dockedX, y: dockedY)
                    let nextX = min(max(origin.x + value.translation.width, minX), maxX)
                    let nextY = min(max(origin.y + value.translation.height, minY), maxY)
                    dragPosition = CGPoint(x: nextX, y: nextY)
                }
                .onEnded { value in
                    let origin = dragStartOrigin ?? CGPoint(x: dockedX, y: dockedY)
                    let finalX = min(max(origin.x + value.translation.width, minX), maxX)
                    let finalY = min(max(origin.y + value.translation.height, minY), maxY)
                    let centerX = finalX + hitWidth * 0.5
                    store.floatingBallOnRightEdge = centerX >= containerSize.width * 0.5
                    let spanY = max(maxY - minY, 1.0)
                    store.floatingBallVerticalRatio = Double(min(max((finalY - minY) / spanY, 0.05), 0.92))
                    isDragging = false
                    dragStartedIdle = false
                    dragStartOrigin = nil
                    store.touchFloatingBall()
                    idleRevision &+= 1
                }
        )
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("打开远控控制中心")
        .accessibilityAddTraits(.isButton)
    }

    private var amberViewOnlyLockBadge: some View {
        ZStack {
            Circle()
                .fill(colors.warningSoft)
            Circle()
                .strokeBorder(colors.warning.opacity(0.55), lineWidth: 1)
            Image(systemName: "lock.fill")
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(colors.warning)
        }
        .frame(width: 28, height: 28)
    }
}
#endif
