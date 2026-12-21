// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import NnDeskIOSCore
import SwiftUI

/// 应用全局路由与会话浮层宿主：
/// - 承载三栏主控台、独立设备详情页、全屏沉浸远控会话（及会话内右侧 `380pt` 文件/端口映射抽屉）与独立全屏工具页；
/// - 联动 `OrientationManager` 在进出远控会话时自动按偏好旋转屏幕并控制屏幕常亮；
/// - 监听 `scenePhase` 驱动前后台硬解暂停/恢复与修饰键安全释放；
/// - 展示共享内核初始化失败诊断横幅与底部实心 `StableToastBanner`。
@MainActor
public struct RootNavigationHost: View {
    @Environment(\.nnDeskColors) private var colors
    @Environment(\.nnDeskMetrics) private var metrics
    @Environment(\.nnDeskMotion) private var motion
    @Environment(\.scenePhase) private var scenePhase

    @Bindable private var container: AppContainer
    @State private var orientationManager = OrientationManager()

    /// 记录进入独立工具页前的详情设备 ID，使从工具页点击返回后精准回到原设备详情页。
    @State private var previousDetailDeviceId: String?

    public init(container: AppContainer) {
        self.container = container
    }

    private var isShowingConsoleTabs: Bool {
        if case .console = container.activeRoute { return true }
        return false
    }

    public var body: some View {
        ZStack {
            routeDestinationView
                .animation(motion.transitionAnimation, value: container.activeRoute)

            // 共享内核启动失败显式诊断覆盖条（严禁静默假后端兜底）
            if case .failed(let errorText) = container.bootstrapState {
                bootstrapFailureOverlay(message: errorText)
            }

            // 全局底部实心不透底 Toast 悬浮层
            VStack {
                Spacer()
                StableToastBanner(
                    message: container.toast?.text,
                    isError: container.toast?.style == .error || container.toast?.style == .warning,
                    onDismiss: {
                        container.dismissToast()
                    }
                )
                .frame(maxWidth: CGFloat(metrics.consoleMaxWidth))
                .padding(.bottom, isShowingConsoleTabs ? 72 : 14)
            }
        }
        .onChange(of: container.activeRoute) { oldRoute, newRoute in
            if case .deviceDetail(let devId) = oldRoute,
               case .standaloneTool = newRoute
            {
                previousDetailDeviceId = devId
            } else if case .console = newRoute {
                previousDetailDeviceId = nil
            }
            syncOrientationForRoute(newRoute)
        }
        .onChange(of: scenePhase) { _, nextPhase in
            let mapped: AppScenePhase = switch nextPhase {
            case .active: .active
            case .inactive: .inactive
            case .background: .background
            @unknown default: .inactive
            }
            container.handleScenePhase(mapped)
        }
        .onAppear {
            syncOrientationForRoute(container.activeRoute)
        }
    }

    // MARK: - 顶层路由分发

    @ViewBuilder
    private var routeDestinationView: some View {
        switch container.activeRoute {
        case .console:
            ConsoleRootView(container: container)

        case .deviceDetail(let deviceId):
            DeviceDetailView(container: container, deviceId: deviceId)
                .id(container.consoleStore.device(byId: deviceId).map(DeviceCredentialKey.init))

        case .remoteSession:
            remoteSessionWithDrawers

        case .standaloneTool(let kind, _):
            standaloneToolHost(for: kind)
        }
    }

    // MARK: - 全屏沉浸远控会话 + 会话内 380pt 右侧工具抽屉

    private var remoteSessionWithDrawers: some View {
        let activeDrawer = container.sessionStore.activeDrawer
        let hasToolOverlay = activeDrawer == .fileTransfer ||
            activeDrawer == .portForward

        return GeometryReader { proxy in
            let safeDrawerWidth = min(CGFloat(metrics.toolDrawerWidth), max(proxy.size.width, 1))

            ZStack(alignment: .trailing) {
                RemoteSessionView(
                    store: container.sessionStore,
                    externalOverlayOpen: hasToolOverlay,
                    onToggleLandscape: { isCurrentlyLandscape in
                        orientationManager.setSessionLandscape(!isCurrentlyLandscape)
                    },
                    onMinimizeSession: {
                        container.minimizeSessionToConsole()
                    },
                    onOpenFileTransfer: {
                        Task {
                            await container.openSessionDrawerTool(.fileTransfer)
                        }
                    },
                    onOpenPortForward: {
                        Task {
                            await container.openSessionDrawerTool(.portForward)
                        }
                    },
                    onExitSession: {
                        Task {
                            await container.exitActiveSession()
                        }
                    }
                )

                if activeDrawer == .fileTransfer || activeDrawer == .portForward {
                    colors.scrim
                        .ignoresSafeArea()
                        .contentShape(Rectangle())
                        .onTapGesture {
                            container.closeSessionDrawer()
                        }
                        .transition(.opacity)

                    Group {
                        if activeDrawer == .fileTransfer {
                            FileTransferView(
                                store: container.fileTransferStore,
                                inSessionDrawer: true,
                                onBack: {
                                    container.closeSessionDrawer()
                                }
                            )
                        } else {
                            PortForwardView(
                                store: container.portForwardStore,
                                inSessionDrawer: true,
                                onBack: {
                                    container.closeSessionDrawer()
                                }
                            )
                        }
                    }
                    .frame(width: safeDrawerWidth)
                    .frame(maxHeight: .infinity)
                    .background(colors.popupSurface.ignoresSafeArea())
                    .overlay(alignment: .leading) {
                        Rectangle()
                            .fill(colors.popupBorder)
                            .frame(width: 1)
                            .ignoresSafeArea()
                    }
                    .transition(.move(edge: .trailing).combined(with: .opacity))
                }

            }
            .animation(motion.transitionAnimation, value: activeDrawer)
        }
    }

    // MARK: - 独立全屏专业工具宿主

    @ViewBuilder
    private func standaloneToolHost(for kind: StandaloneToolKind) -> some View {
        switch kind {
        case .fileTransfer:
            FileTransferView(
                store: container.fileTransferStore,
                inSessionDrawer: false,
                onBack: {
                    Task {
                        await container.fileTransferStore.close()
                        popFromStandaloneTool()
                    }
                }
            )

        case .portForward:
            PortForwardView(
                store: container.portForwardStore,
                inSessionDrawer: false,
                onBack: {
                    Task {
                        await container.portForwardStore.close()
                        popFromStandaloneTool()
                    }
                }
            )
        }
    }

    private func popFromStandaloneTool() {
        if let prevId = previousDetailDeviceId,
           container.consoleStore.device(byId: prevId) != nil
        {
            container.openDeviceDetail(deviceId: prevId)
        } else {
            container.navigateBackToConsole()
        }
    }

    // MARK: - 运行时初始化失败显式重试横幅

    private func bootstrapFailureOverlay(message: String) -> some View {
        let cardShape = RoundedRectangle(cornerRadius: 12, style: .continuous)

        return VStack {
            HStack(spacing: 10) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .font(.system(size: 18))
                    .foregroundStyle(colors.danger)

                VStack(alignment: .leading, spacing: 3) {
                    Text("核心网络引擎启动失败")
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(colors.foreground)

                    Text(message)
                        .font(.system(size: 12))
                        .foregroundStyle(colors.muted)
                        .lineLimit(2)
                }
                .frame(maxWidth: .infinity, alignment: .leading)

                Button {
                    Task {
                        await container.retryBootstrap()
                    }
                } label: {
                    Text("重试")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(colors.primaryForeground)
                        .padding(.horizontal, 14)
                        .padding(.vertical, 8)
                        .background(
                            Capsule(style: .continuous)
                                .fill(colors.accent)
                        )
                        .frame(minHeight: 48)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(cardShape.fill(colors.surface))
            .overlay(cardShape.strokeBorder(colors.danger.opacity(0.45), lineWidth: 1))
            .shadow(color: colors.scrim.opacity(0.3), radius: 8, x: 0, y: 4)
            .padding(.horizontal, 16)
            .padding(.top, 60)

            Spacer()
        }
    }

    private func syncOrientationForRoute(_ route: NnDeskAppRoute) {
        if case .remoteSession = route {
            orientationManager.enterRemoteSession(
                preferLandscape: container.consoleStore.settings.defaultLandscape
            )
        } else if orientationManager.isInRemoteSession {
            orientationManager.exitRemoteSession()
        }
    }
}
#endif
