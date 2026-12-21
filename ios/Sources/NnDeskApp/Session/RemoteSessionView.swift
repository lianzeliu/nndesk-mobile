// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import Combine
import Foundation
import NnDeskIOSCore
import SwiftUI
import UIKit

/// 横屏沉浸式远程桌面顶层视窗（`RemoteSessionView`）：
/// 1. 启用 `.persistentSystemOverlays(.hidden)` 自动隐藏底部 Home Indicator 与顶部状态栏，并精细传递灵动岛（Dynamic Island）安全边距；
/// 2. **上层独立裁切视口（`.clipped()`）**：将 `SampleBufferVideoView`、`CursorOverlayCanvas` 与 `TouchGestureOverlay`
///    共置于同一严格裁剪容器内，底部弹起内置 PC 键盘或系统中文输入法时自动按光标位置上推聚焦，**绝不越界穿透到键盘之上**；
/// 3. **零背景重影**：打开控制中心或文件/端口映射抽屉时自动隐藏贴边悬浮球与顶部 HUD 微胶囊；
/// 4. **零卡键生命周期守卫**：切入 `观看模式`、退后台、失焦或退出远控时立即释放全部修饰键与鼠标拖拽锁。
@MainActor
public struct RemoteSessionView: View {
    @Environment(\.nnDeskColors) var colors
    @Environment(\.nnDeskMetrics) var metrics
    @Environment(\.nnDeskMotion) private var motion
    @Environment(\.displayScale) private var displayScale

    @Bindable public var store: RemoteSessionStore
    public let externalOverlayOpen: Bool
    public let onToggleLandscape: (Bool) -> Void
    public let onMinimizeSession: () -> Void
    public let onOpenFileTransfer: () -> Void
    public let onOpenPortForward: () -> Void
    public let onExitSession: () -> Void

    @State private var systemKeyboardHeightPts: CGFloat = 0
    @State private var externalMouseActive: Bool = false
    @State private var touchRipple: DirectTouchRippleSnapshot?
    @State private var rippleTask: Task<Void, Never>?
    /// 经外层未忽略安全区的透明探针实时采集的真实灵动岛 / 刘海 / Home Indicator 安全边距。
    @State private var observedSafeAreaInsets: EdgeInsets = EdgeInsets()

    public init(
        store: RemoteSessionStore,
        externalOverlayOpen: Bool = false,
        onToggleLandscape: @escaping (Bool) -> Void = { _ in },
        onMinimizeSession: @escaping () -> Void = {},
        onOpenFileTransfer: @escaping () -> Void,
        onOpenPortForward: @escaping () -> Void,
        onExitSession: @escaping () -> Void
    ) {
        self.store = store
        self.externalOverlayOpen = externalOverlayOpen
        self.onToggleLandscape = onToggleLandscape
        self.onMinimizeSession = onMinimizeSession
        self.onOpenFileTransfer = onOpenFileTransfer
        self.onOpenPortForward = onOpenPortForward
        self.onExitSession = onExitSession
    }

    private var effectiveKeyboardMode: SessionKeyboardMode {
        store.snapshot.interactionMode == .viewOnly ? .hidden : store.keyboardMode
    }

    private var anyOverlayOpen: Bool {
        externalOverlayOpen || store.activeDrawer != .none
    }

    public var body: some View {
        ZStack {
            GeometryReader { proxy in
                let fullSize = proxy.size
                let insets = observedSafeAreaInsets
                let bottomOccluded = computeBottomOccludedHeight(fullSize: fullSize, safeAreaInsets: insets)
                let visibleHeight = max(fullSize.height - bottomOccluded, 1.0)

                ZStack(alignment: .topLeading) {
                    colors.videoCanvasBackdrop
                        .ignoresSafeArea()

                    VStack(spacing: 0) {
                        // 上层独立物理裁切视口：视频硬解层 + 0ms 本地光标 + 触控/键鼠直通层严格同域裁剪
                        ZStack(alignment: .topLeading) {
                            SampleBufferVideoView(
                                viewport: store.viewport,
                                videoRenderer: store.videoRenderer
                            )
                            .frame(width: fullSize.width, height: visibleHeight)

                            CursorOverlayCanvas(
                                interactionMode: store.snapshot.interactionMode,
                                externalMouseActive: externalMouseActive,
                                cursorNormalized: store.localCursorNormalized,
                                remoteCursor: store.cursor,
                                viewport: store.viewport,
                                touchRipple: touchRipple
                            )
                            .frame(width: fullSize.width, height: visibleHeight)

                            TouchGestureOverlay(
                                store: store,
                                isCanvasFirstResponderDesired: effectiveKeyboardMode != .systemIme
                                    && !anyOverlayOpen
                                    && store.snapshot.interactionMode != .viewOnly,
                                onDirectTouchRipple: { point in
                                    triggerTapRipple(at: point)
                                },
                                onExternalMouseDetected: {
                                    externalMouseActive = true
                                },
                                onExternalKeyboardDetected: {
                                    if store.keyboardMode == .builtinPc {
                                        store.setKeyboardMode(.hidden)
                                    }
                                }
                            )
                            .frame(width: fullSize.width, height: visibleHeight)

                            if !anyOverlayOpen {
                                topTelemetryAndStatusOverlay(safeAreaInsets: insets)
                            }

                            VirtualMouseCapsuleView(
                                store: store,
                                containerSize: CGSize(width: fullSize.width, height: visibleHeight),
                                safeAreaInsets: insets,
                                hiddenByOverlay: anyOverlayOpen
                            )

                            FloatingControlBallView(
                                store: store,
                                containerSize: CGSize(width: fullSize.width, height: visibleHeight),
                                safeAreaInsets: insets,
                                hiddenByOverlay: externalOverlayOpen,
                                onTapOpenControlCenter: {
                                    store.activeDrawer = .controlCenter
                                }
                            )
                        }
                        .frame(width: fullSize.width, height: visibleHeight)
                        .clipped()
                        .coordinateSpace(name: "sessionUpperViewport")

                        // 下层虚拟键盘停靠坞（完全位于 `.clipped()` 裁切区之外，零光标越界）
                        bottomKeyboardDock(fullSize: fullSize, safeAreaInsets: insets)
                    }

                    // 建连多阶段握手或失败恢复居中轻卡片（随时可取消，绝不死锁）
                    lifecycleStateCardOverlay

                    // 毛玻璃控制中心抽屉
                    if store.activeDrawer == .controlCenter {
                        ControlCenterSheetView(
                            store: store,
                            containerSize: fullSize,
                            safeAreaInsets: insets,
                            onDismiss: {
                                store.activeDrawer = .none
                            },
                            onToggleLandscape: onToggleLandscape,
                            onMinimizeSession: onMinimizeSession,
                            onOpenFileTransfer: onOpenFileTransfer,
                            onOpenPortForward: onOpenPortForward,
                            onExitSession: onExitSession
                        )
                    }
                }
                .onAppear {
                    refreshDeviceMaxFps()
                    syncViewport(fullSize: fullSize, bottomOccluded: bottomOccluded)
                    resyncWindowFitForContainerSize(fullSize)
                }
                .onChange(of: fullSize) { _, nextSize in
                    let nextOccluded = computeBottomOccludedHeight(fullSize: nextSize, safeAreaInsets: insets)
                    syncViewport(fullSize: nextSize, bottomOccluded: nextOccluded)
                    resyncWindowFitForContainerSize(nextSize)
                }
                .onChange(of: bottomOccluded) { _, nextOccluded in
                    syncViewport(fullSize: fullSize, bottomOccluded: nextOccluded)
                }
            }
            .ignoresSafeArea(.container)
            .ignoresSafeArea(.keyboard)
        }
        .overlay {
            // 位于 `.ignoresSafeArea` 之外的透明几何探针，确保实时读取真实灵动岛 / 刘海 / Home Indicator 安全边距而非归零。
            GeometryReader { safeProxy in
                NnDeskPalette.clear
                    .onAppear {
                        observedSafeAreaInsets = safeProxy.safeAreaInsets
                    }
                    .onChange(of: safeProxy.safeAreaInsets) { _, nextInsets in
                        observedSafeAreaInsets = nextInsets
                    }
            }
            .allowsHitTesting(false)
        }
        .statusBarHidden(true)
        .persistentSystemOverlays(.hidden)
        .onChange(of: store.snapshot.interactionMode) { _, nextMode in
            if nextMode == .viewOnly {
                store.releaseAllModifiersAndLocks()
                store.setKeyboardMode(.hidden)
            }
        }
        .onChange(of: store.snapshot.phase) { _, nextPhase in
            // 仅在无错误文案的干净关闭态自动退出回主控台；远端异常关闭（`.failed` 或携带错误）绝不静默踢回控制台。
            if nextPhase == .closed && store.snapshot.lastError == nil {
                onExitSession()
            } else if nextPhase != .streaming {
                store.releaseAllModifiersAndLocks()
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillChangeFrameNotification)) { note in
            updateSystemKeyboardHeight(from: note)
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { _ in
            systemKeyboardHeightPts = 0
        }
        .onDisappear {
            rippleTask?.cancel()
            store.releaseAllModifiersAndLocks()
        }
    }

    // MARK: - 底部键盘坞与遮挡高度计算

    @ViewBuilder
    private func bottomKeyboardDock(fullSize: CGSize, safeAreaInsets: EdgeInsets) -> some View {
        switch effectiveKeyboardMode {
        case .hidden:
            EmptyView()
        case .builtinPc:
            PcVirtualKeyboardView(
                store: store,
                containerSize: fullSize,
                safeAreaInsets: safeAreaInsets
            )
            .transition(.move(edge: .bottom).combined(with: .opacity))
        case .systemIme:
            VStack(spacing: 0) {
                ExtendedShortcutBarView(
                    store: store,
                    safeAreaInsets: safeAreaInsets
                )
                if systemKeyboardHeightPts > 0 {
                    NnDeskPalette.clear
                        .frame(height: systemKeyboardHeightPts)
                }
            }
        }
    }

    private func computeBottomOccludedHeight(fullSize: CGSize, safeAreaInsets: EdgeInsets) -> CGFloat {
        switch effectiveKeyboardMode {
        case .hidden:
            return 0
        case .builtinPc:
            let contentH = PcVirtualKeyboardView.preferredContentHeight(
                for: fullSize,
                ratio: metrics.pcKeyboardLandscapeHeightRatio
            )
            return contentH + max(safeAreaInsets.bottom, 5) + 4
        case .systemIme:
            return CGFloat(metrics.shortcutBarHeight) + systemKeyboardHeightPts
        }
    }

    private func syncViewport(fullSize: CGSize, bottomOccluded: CGFloat) {
        guard fullSize.width > 1, fullSize.height > 1 else { return }
        withAnimation(motion.transitionAnimation) {
            store.updateViewportGeometry(
                size: ViewportSize(width: fullSize.width, height: fullSize.height),
                bottomOccludedPts: Double(max(bottomOccluded, 0))
            )
        }
    }

    private func resyncWindowFitForContainerSize(_ fullSize: CGSize) {
        guard store.snapshot.grantedFullControl, store.snapshot.interactionMode != .viewOnly else { return }
        let isTablet = UIDevice.current.userInterfaceIdiom == .pad || min(fullSize.width, fullSize.height) >= 600
        store.scheduleMobileWindowFitViewportResyncIfNeeded(
            unoccludedSize: ViewportSize(width: fullSize.width, height: fullSize.height),
            displayScale: displayScale,
            isTablet: isTablet
        )
    }

    /// 将屏幕坐标系下的 `keyboardFrameEnd` 转换至前景活跃 `keyWindow` 求底部停靠交集高度，
    /// 摒弃旧版全局主屏幕单例读取并完美兼容 iPad 分屏多窗口与悬浮小键盘。
    private func updateSystemKeyboardHeight(from notification: Notification) {
        guard let endFrame = notification.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? CGRect else {
            return
        }
        guard let activeScene = activeForegroundWindowScene(),
              let window = activeScene.keyWindow
                  ?? activeScene.windows.first(where: \.isKeyWindow)
                  ?? activeScene.windows.first
        else {
            systemKeyboardHeightPts = 0
            return
        }
        let frameInWindow = window.convert(endFrame, from: activeScene.coordinateSpace)
        let intersection = window.bounds.intersection(frameInWindow)
        if !intersection.isNull, intersection.maxY >= window.bounds.maxY - 4 {
            systemKeyboardHeightPts = max(0, intersection.height)
        } else {
            systemKeyboardHeightPts = 0
        }
    }

    private func refreshDeviceMaxFps() {
        let maxHz = activeForegroundWindowScene()?.screen.maximumFramesPerSecond ?? 60
        store.maxScreenFps = Int32(min(max(maxHz, 60), 120))
    }

    private func activeForegroundWindowScene() -> UIWindowScene? {
        UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .first { $0.activationState == .foregroundActive || $0.activationState == .foregroundInactive }
    }

    private func triggerTapRipple(at point: CGPoint) {
        rippleTask?.cancel()
        touchRipple = DirectTouchRippleSnapshot(point: point, progress: 0.15)
        rippleTask = Task { @MainActor in
            let steps = 4
            for idx in 1...steps {
                try? await Task.sleep(nanoseconds: 32_000_000)
                guard !Task.isCancelled else { return }
                touchRipple = DirectTouchRippleSnapshot(point: point, progress: Double(idx) / Double(steps))
            }
            touchRipple = nil
        }
    }
}
#endif
