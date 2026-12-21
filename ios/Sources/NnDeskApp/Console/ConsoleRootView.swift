// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import NnDeskIOSCore
import SwiftUI

/// 三栏主控台根视图（顶栏 `NN` 徽标 + `nnDesk` + 口令快连 + 旋转刷新，底栏 `设备 | 远程协助 | 我的`）。
///
/// 设计原因与约束：
/// - 若后台保活远控会话，顶栏下方紧贴渲染 `ActiveSessionReturnStrip` 供一键秒回桌面。
@MainActor
public struct ConsoleRootView: View {
    @Environment(\.nnDeskColors) private var colors
    @Environment(\.nnDeskMetrics) private var metrics
    @Environment(\.nnDeskMotion) private var motion

    @Bindable private var container: AppContainer

    public init(container: AppContainer) {
        self.container = container
    }

    private var consoleStore: ConsoleStore {
        container.consoleStore
    }

    public var body: some View {
        VStack(spacing: 0) {
            consoleTopBar

            if container.hasActiveSession {
                let peerTitle = container.sessionStore.snapshot.remoteHostName.isEmpty
                    ? "远端电脑"
                    : container.sessionStore.snapshot.remoteHostName
                ActiveSessionReturnStrip(
                    peerName: peerTitle,
                    onReturnSession: {
                        container.returnToActiveSession()
                    },
                    onDisconnect: {
                        Task {
                            await container.exitActiveSession()
                        }
                    }
                )
            }

            GeometryReader { geo in
                let maxContentWidth = min(geo.size.width, CGFloat(metrics.consoleMaxWidth))
                ZStack(alignment: .top) {
                    colors.surfaceSubtle.ignoresSafeArea()

                    Group {
                        switch consoleStore.selectedTab {
                        case .devices:
                            DevicesTabView(container: container)
                        case .remoteAssist:
                            RemoteAssistTabView(container: container)
                        case .profile:
                            ProfileSettingsTabView(container: container)
                        }
                    }
                    .frame(width: maxContentWidth)
                    .frame(maxHeight: .infinity, alignment: .top)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }

            consoleBottomTabBar
        }
        .background(colors.sidebar.ignoresSafeArea())
    }

    // MARK: - 56pt 极简品牌顶栏

    private var consoleTopBar: some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                HStack(spacing: 9) {
                    NnDesk2BLogoCanvas(size: 24)
                    Text("nnDesk")
                        .font(.system(size: 18, weight: .semibold))
                        .foregroundStyle(colors.foreground)
                }

                Spacer()

                HStack(spacing: 2) {
                    if consoleStore.selectedTab != .remoteAssist {
                        Button {
                            withAnimation(motion.transitionAnimation) {
                                consoleStore.selectedTab = .remoteAssist
                            }
                        } label: {
                            Image(systemName: "link")
                                .font(.system(size: 17, weight: .medium))
                                .foregroundStyle(colors.muted)
                                .frame(width: 48, height: 48)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("口令快连")
                    }

                    Button {
                        Task {
                            await consoleStore.refreshDevices()
                        }
                    } label: {
                        Image(systemName: "arrow.clockwise")
                            .font(.system(size: 17, weight: .medium))
                            .foregroundStyle(colors.muted)
                            .rotationEffect(.degrees(consoleStore.isRefreshing && motion.motionAllowed ? 360 : 0))
                            .animation(
                                consoleStore.isRefreshing && motion.motionAllowed
                                    ? .linear(duration: 0.8).repeatForever(autoreverses: false)
                                    : .default,
                                value: consoleStore.isRefreshing
                            )
                            .frame(width: 48, height: 48)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("刷新设备在线状态")
                }
            }
            .padding(.leading, 16)
            .padding(.trailing, 6)
            .frame(height: CGFloat(metrics.topBarHeight))
            .background(colors.sidebar)

            Rectangle()
                .fill(colors.border)
                .frame(height: 1)
        }
    }

    // MARK: - 64pt 底部三栏导航栏

    private var consoleBottomTabBar: some View {
        VStack(spacing: 0) {
            Rectangle()
                .fill(colors.border)
                .frame(height: 1)

            HStack(spacing: 0) {
                ForEach(ConsoleTab.allCases) { tab in
                    let isSelected = consoleStore.selectedTab == tab
                    Button {
                        withAnimation(motion.transitionAnimation) {
                            consoleStore.selectedTab = tab
                        }
                    } label: {
                        VStack(spacing: 3) {
                            ZStack {
                                Capsule(style: .continuous)
                                    .fill(isSelected ? colors.selected : NnDeskPalette.clear)
                                    .frame(width: 56, height: 28)

                                Image(systemName: tabSymbolName(for: tab, selected: isSelected))
                                    .font(.system(size: 17, weight: isSelected ? .semibold : .regular))
                                    .foregroundStyle(isSelected ? colors.accent : colors.muted)
                            }

                            Text(tab.title)
                                .font(.system(size: CGFloat(metrics.fontMicro), weight: isSelected ? .semibold : .medium))
                                .foregroundStyle(isSelected ? colors.foreground : colors.muted)
                        }
                        .frame(maxWidth: .infinity, minHeight: 52)
                        .padding(.vertical, 6)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(tab.title)
                }
            }
            .padding(.horizontal, 8)
            .frame(height: CGFloat(metrics.bottomBarHeight))
            .background(colors.sidebar)
        }
    }

    private func tabSymbolName(for tab: ConsoleTab, selected: Bool) -> String {
        switch tab {
        case .devices:
            "desktopcomputer"
        case .remoteAssist:
            selected ? "arrow.left.arrow.right.circle.fill" : "arrow.left.arrow.right.circle"
        case .profile:
            selected ? "person.crop.circle.fill" : "person.crop.circle"
        }
    }
}
#endif
