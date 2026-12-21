// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import Foundation
import NnDeskIOSCore
import NnDeskIOSPlatform
import SwiftUI
import UIKit

/// 横屏右侧 `336pt` 侧滑抽屉 / 竖屏底弹控制中心主面板（`ControlCenterSheetView`）：
/// - 置顶固定非滚动连接头栏：**完整双行展示主机名、`LAN P2P · XXms · XXfps` 与 `1920×1080 · HEVC`（零省略号腰斩截断）** + 危险红 `退出远控`；
/// - 三态操控模式分段切换（`鼠标指针 | 触屏直点 | 观看模式`）+ `虚拟鼠标快捷胶囊` 开关；
/// - `5+1` 高频工具宫格（虚拟键盘、剪贴板同步、文件传输、端口映射、复位视角/刷新画面、横竖屏切换）；
/// - 全部交互热区严格 `>= 48pt`，展开期间外部悬浮球与顶部微胶囊已同步隐藏消除重影。
@MainActor
public struct ControlCenterSheetView: View {
    @Environment(\.nnDeskColors) private var colors
    @Environment(\.nnDeskMetrics) private var metrics
    @Environment(\.nnDeskMotion) private var motion

    @Bindable public var store: RemoteSessionStore
    public let containerSize: CGSize
    public let safeAreaInsets: EdgeInsets
    public let onDismiss: () -> Void
    public let onToggleLandscape: (Bool) -> Void
    public let onMinimizeSession: () -> Void
    public let onOpenFileTransfer: () -> Void
    public let onOpenPortForward: () -> Void
    public let onExitSession: () -> Void

    @State private var headerDiagnosisExpanded: Bool = false

    public init(
        store: RemoteSessionStore,
        containerSize: CGSize,
        safeAreaInsets: EdgeInsets,
        onDismiss: @escaping () -> Void,
        onToggleLandscape: @escaping (Bool) -> Void,
        onMinimizeSession: @escaping () -> Void = {},
        onOpenFileTransfer: @escaping () -> Void,
        onOpenPortForward: @escaping () -> Void,
        onExitSession: @escaping () -> Void
    ) {
        self.store = store
        self.containerSize = containerSize
        self.safeAreaInsets = safeAreaInsets
        self.onDismiss = onDismiss
        self.onToggleLandscape = onToggleLandscape
        self.onMinimizeSession = onMinimizeSession
        self.onOpenFileTransfer = onOpenFileTransfer
        self.onOpenPortForward = onOpenPortForward
        self.onExitSession = onExitSession
    }

    private var isLandscape: Bool {
        containerSize.width >= containerSize.height
    }

    public var body: some View {
        let panelAlignment: Alignment = {
            guard isLandscape else { return .bottom }
            return store.floatingBallOnRightEdge ? .trailing : .leading
        }()

        ZStack(alignment: panelAlignment) {
            colors.scrim
                .ignoresSafeArea()
                .contentShape(Rectangle())
                .onTapGesture(perform: onDismiss)

            drawerPanel
                .transition(
                    isLandscape
                        ? .move(edge: store.floatingBallOnRightEdge ? .trailing : .leading).combined(with: .opacity)
                        : .move(edge: .bottom).combined(with: .opacity)
                )
        }
        .animation(motion.transitionAnimation, value: store.activeDrawer)
    }

    private var drawerPanel: some View {
        let shape = RoundedRectangle(cornerRadius: CGFloat(metrics.radiusSheet), style: .continuous)
        let maxSheetHeight = max(containerSize.height * 0.84, 260)

        return VStack(spacing: 0) {
            pinnedHeader
                .padding(.horizontal, CGFloat(metrics.lg))
                .padding(.top, CGFloat(metrics.lg))
                .padding(.bottom, CGFloat(metrics.md))

            Rectangle()
                .fill(colors.border)
                .frame(height: CGFloat(metrics.hairline))

            ScrollView(.vertical, showsIndicators: true) {
                VStack(alignment: .leading, spacing: CGFloat(metrics.md)) {
                    if headerDiagnosisExpanded {
                        LinkDiagnosisCardView(
                            title: "会话链路诊断",
                            diagnosis: store.linkDiagnosis,
                            isDiagnosing: store.isDiagnosingLink,
                            errorMessage: store.linkDiagnosisError,
                            compactInDrawer: true,
                            onRunDiagnosis: {
                                Task { await store.runSessionLinkDiagnosis() }
                            },
                            onCopiedFeedback: { msg in
                                store.notifyCopiedFeedback(msg)
                            }
                        )
                    }

                    modeSegmentedSelector

                    ControlCenterSwitchRow(
                        title: "虚拟鼠标快捷胶囊",
                        subtitle: "悬浮左键拖拽锁、平滑滚轮与右键快捷条（单手框选更顺手）",
                        isOn: store.virtualMouseVisible,
                        isEnabled: store.snapshot.interactionMode != .viewOnly
                    ) { next in
                        store.setVirtualMouseVisible(next)
                    }

                    quickToolsMatrix

                    Rectangle()
                        .fill(colors.border)
                        .frame(height: CGFloat(metrics.hairline))

                    ControlCenterSectionsView(
                        store: store,
                        containerSize: containerSize,
                        onDismissDrawer: onDismiss
                    )
                }
                .padding(.horizontal, CGFloat(metrics.lg))
                .padding(.top, CGFloat(metrics.md))
                .padding(.bottom, max(safeAreaInsets.bottom, 16) + 12)
            }
            .clipped()
        }
        .frame(
            width: isLandscape ? CGFloat(metrics.controlDrawerWidth) : containerSize.width,
            alignment: .top
        )
        .frame(
            maxHeight: isLandscape ? max(containerSize.height - 16, 200) : maxSheetHeight
        )
        .background(shape.fill(colors.popupSurface))
        .overlay(shape.strokeBorder(colors.popupBorder, lineWidth: CGFloat(metrics.hairline)))
        .padding(.leading, isLandscape && !store.floatingBallOnRightEdge ? max(safeAreaInsets.leading, 8) : 0)
        .padding(.trailing, isLandscape && store.floatingBallOnRightEdge ? max(safeAreaInsets.trailing, 8) : 0)
        .padding(.vertical, isLandscape ? 8 : 0)
    }

    // MARK: - 零截断连接头栏（支持点击展开白话链路诊断区）

    private var pinnedHeader: some View {
        let btnShape = RoundedRectangle(cornerRadius: CGFloat(metrics.radiusCtrl), style: .continuous)
        let hostTitle = store.snapshot.remoteHostName.isEmpty ? "远端电脑" : store.snapshot.remoteHostName

        return HStack(alignment: .center, spacing: 6) {
            Button {
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                withAnimation(motion.transitionAnimation) {
                    headerDiagnosisExpanded.toggle()
                }
                if headerDiagnosisExpanded && store.linkDiagnosis == nil && !store.isDiagnosingLink {
                    Task { await store.runSessionLinkDiagnosis() }
                }
            } label: {
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 5) {
                        Text(hostTitle)
                            .font(.system(size: CGFloat(metrics.fontHeading), weight: .semibold))
                            .foregroundStyle(colors.foreground)
                            .lineLimit(1)

                        Image(systemName: headerDiagnosisExpanded ? "chevron.up.circle.fill" : "stethoscope.circle")
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(colors.accent)
                    }

                    Text(store.snapshot.headerTelemetryLine)
                        .font(.system(size: CGFloat(metrics.monoXs), weight: .medium, design: .monospaced))
                        .monospacedDigit()
                        .foregroundStyle(colors.muted)
                        .lineLimit(1)
                        .minimumScaleFactor(0.78)

                    Text(store.snapshot.headerResolutionCodecLine)
                        .font(.system(size: CGFloat(metrics.monoXs), weight: .regular, design: .monospaced))
                        .monospacedDigit()
                        .foregroundStyle(colors.subtle)
                        .lineLimit(1)
                        .minimumScaleFactor(0.78)
                }
                .frame(maxWidth: .infinity, minHeight: CGFloat(metrics.minTouchTarget), alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("展开或收起链路智能诊断")

            Button {
                UIImpactFeedbackGenerator(style: .light).impactOccurred()
                store.releaseAllModifiersAndLocks()
                onDismiss()
                onMinimizeSession()
            } label: {
                Text("最小化")
                    .font(.system(size: CGFloat(metrics.fontXs), weight: .semibold))
                    .foregroundStyle(colors.foreground)
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
                    .padding(.horizontal, 10)
                    .frame(minHeight: CGFloat(metrics.minTouchTarget))
                    .background(btnShape.fill(colors.surfaceSubtle))
                    .overlay(btnShape.strokeBorder(colors.borderStrong, lineWidth: CGFloat(metrics.hairline)))
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("最小化远控返回主控台")

            Button {
                UIImpactFeedbackGenerator(style: .medium).impactOccurred()
                store.releaseAllModifiersAndLocks()
                onDismiss()
                onExitSession()
            } label: {
                Text("退出远控")
                    .font(.system(size: CGFloat(metrics.fontSm), weight: .semibold))
                    .foregroundStyle(colors.danger)
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
                    .padding(.horizontal, 11)
                    .frame(minHeight: CGFloat(metrics.minTouchTarget))
                    .background(btnShape.fill(colors.dangerSoft))
                    .overlay(btnShape.strokeBorder(colors.danger.opacity(0.45), lineWidth: CGFloat(metrics.hairline)))
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("退出远控")
        }
    }

    // MARK: - 三态操控模式分段器（当被控端仅授予只读观看权限时锁定禁用控制态）

    private var modeSegmentedSelector: some View {
        let outerShape = RoundedRectangle(cornerRadius: CGFloat(metrics.radiusCtrl), style: .continuous)
        let innerShape = RoundedRectangle(cornerRadius: CGFloat(metrics.radiusSm), style: .continuous)
        let fullControlAllowed = store.snapshot.grantedFullControl

        return HStack(spacing: 3) {
            ForEach(SessionInteractionMode.allCases, id: \.rawValue) { mode in
                let selected = store.snapshot.interactionMode == mode
                let modeEnabled = mode == .viewOnly || fullControlAllowed
                let fgColor: Color = {
                    if selected { return colors.primaryForeground }
                    return modeEnabled ? colors.foreground : colors.subtle
                }()

                Button {
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    store.setInteractionMode(mode)
                } label: {
                    Text(mode.compactTitle)
                        .font(.system(size: CGFloat(metrics.fontSm), weight: selected ? .semibold : .medium))
                        .foregroundStyle(fgColor)
                        .lineLimit(1)
                        .frame(maxWidth: .infinity, minHeight: CGFloat(metrics.minTouchTarget))
                        .background(innerShape.fill(selected ? colors.accent : colors.surfaceSubtle))
                        .contentShape(innerShape)
                }
                .buttonStyle(.plain)
                .disabled(!modeEnabled)
                .accessibilityLabel(mode.displayTitle)
            }
        }
        .padding(3)
        .background(outerShape.fill(colors.surfaceSubtle))
        .overlay(outerShape.strokeBorder(colors.border, lineWidth: CGFloat(metrics.hairline)))
    }

    // MARK: - 5+1 高频工具宫格

    private var quickToolsMatrix: some View {
        let isZoomed = store.viewport.scale > 1.01 || abs(store.viewport.panX) > 1 || abs(store.viewport.panY) > 1
        let canControl = store.snapshot.grantedFullControl

        return VStack(spacing: 8) {
            HStack(spacing: 8) {
                quickToolTile(icon: "keyboard", label: "虚拟键盘", enabled: canControl) {
                    onDismiss()
                    if store.snapshot.interactionMode == .viewOnly {
                        store.setInteractionMode(.mousePointer)
                    }
                    store.setKeyboardMode(.builtinPc)
                }

                quickToolTile(
                    icon: "doc.on.clipboard",
                    label: "剪贴板同步",
                    enabled: store.snapshot.capabilities.supportsClipboard
                ) {
                    onDismiss()
                    if let text = IosPasteboardBridge.readPlainTextOnUserAction(), !text.isEmpty {
                        Task { await store.sendClipboardText(text) }
                    } else {
                        store.notifyClipboardEmpty()
                    }
                }

                quickToolTile(icon: "folder", label: "文件传输") {
                    store.releaseAllModifiersAndLocks()
                    store.setKeyboardMode(.hidden)
                    onDismiss()
                    onOpenFileTransfer()
                }
            }

            HStack(spacing: 8) {
                quickToolTile(icon: "point.3.connected.trianglepath.dotted", label: "端口映射") {
                    store.releaseAllModifiersAndLocks()
                    store.setKeyboardMode(.hidden)
                    onDismiss()
                    onOpenPortForward()
                }

                if isZoomed {
                    quickToolTile(icon: "arrow.down.right.and.arrow.up.left", label: "复位视角") {
                        store.resetZoom()
                        onDismiss()
                    }
                } else {
                    quickToolTile(icon: "arrow.clockwise", label: "刷新画面") {
                        onDismiss()
                        Task { await store.requestIdr() }
                    }
                }
            }

            quickToolTile(
                icon: "rotate.right",
                label: isLandscape ? "切换为竖屏视图" : "切换为横屏视图"
            ) {
                let currentLandscape = isLandscape
                onDismiss()
                onToggleLandscape(currentLandscape)
            }
        }
    }

    private func quickToolTile(
        icon: String,
        label: String,
        enabled: Bool = true,
        action: @escaping () -> Void
    ) -> some View {
        let shape = RoundedRectangle(cornerRadius: CGFloat(metrics.radiusCtrl), style: .continuous)
        let fg = enabled ? colors.foreground : colors.subtle

        return Button(action: action) {
            VStack(spacing: 5) {
                Image(systemName: icon)
                    .font(.system(size: 17, weight: .medium))
                    .foregroundStyle(fg)
                Text(label)
                    .font(.system(size: CGFloat(metrics.fontMicro), weight: .medium))
                    .foregroundStyle(fg)
                    .lineLimit(1)
            }
            .padding(.vertical, 8)
            .padding(.horizontal, 4)
            .frame(maxWidth: .infinity, minHeight: 54)
            .background(shape.fill(colors.surfaceSubtle))
            .overlay(shape.strokeBorder(colors.border, lineWidth: CGFloat(metrics.hairline)))
            .contentShape(shape)
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
    }
}
#endif
