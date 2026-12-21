// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import NnDeskIOSCore
import SwiftUI

/// 已安装应用与本地路径使用同规格卡片，刷新只更新区块内的状态。
@MainActor
public struct QuickLaunchGridSection: View {
    @Environment(\.nnDeskColors) private var colors
    @Environment(\.nnDeskMotion) private var motion

    public let reachable: Bool
    public let device: DeviceItem
    public let appsState: DeviceAppsState
    public let columns: Int
    public let autoRefreshOnAppear: Bool
    public let onRefreshApps: () -> Void
    public let onLaunchApp: (RemoteAppItem) -> Void
    public let onAddCustomApp: (RemoteAppItem) -> Void
    public let onRemoveCustomApp: (RemoteAppItem) -> Void

    @State private var showAddSheet: Bool = false
    @State private var pendingRemoveItem: RemoteAppItem?
    @State private var searchQuery: String = ""
    @State private var sawOffline = false
    @FocusState private var isSearchFieldFocused: Bool

    public init(
        device: DeviceItem,
        reachable: Bool,
        appsState: DeviceAppsState,
        columns: Int,
        autoRefreshOnAppear: Bool = true,
        onRefreshApps: @escaping () -> Void,
        onLaunchApp: @escaping (RemoteAppItem) -> Void,
        onAddCustomApp: @escaping (RemoteAppItem) -> Void,
        onRemoveCustomApp: @escaping (RemoteAppItem) -> Void
    ) {
        self.reachable = reachable
        self.device = device
        self.appsState = appsState
        self.columns = columns
        self.autoRefreshOnAppear = autoRefreshOnAppear
        self.onRefreshApps = onRefreshApps
        self.onLaunchApp = onLaunchApp
        self.onAddCustomApp = onAddCustomApp
        self.onRemoveCustomApp = onRemoveCustomApp
    }

    private enum GridSlot: Identifiable {
        case app(RemoteAppItem)
        case addButton

        var id: String {
            switch self {
            case .app(let item): "app:\(item.id)"
            case .addButton: "action:add_custom_app"
            }
        }
    }



    private var safeColumns: Int {
        min(max(columns, 2), 3)
    }

    private var mergedApps: [RemoteAppItem] {
        appsState.mergedApps
    }

    private var filteredApps: [RemoteAppItem] {
        RemoteAppSearchFilter.filter(mergedApps, query: searchQuery)
    }

    private var trimmedSearchQuery: String {
        searchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private var gridSlots: [GridSlot] {
        if trimmedSearchQuery.isEmpty {
            return filteredApps.map(GridSlot.app) + [.addButton]
        }
        return filteredApps.map(GridSlot.app)
    }

    private var gridColumnItems: [GridItem] {
        Array(repeating: GridItem(.flexible(), spacing: 10, alignment: .top), count: safeColumns)
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            sectionHeader

            if mergedApps.count >= 8 || !searchQuery.isEmpty {
                searchBar
            }

            if let hint = statusHint {
                Text(hint).font(.caption).foregroundStyle(colors.muted)
            }
            if filteredApps.isEmpty && !trimmedSearchQuery.isEmpty {
                emptySearchMatchBanner
            }

            if !gridSlots.isEmpty {
                LazyVGrid(columns: gridColumnItems, spacing: 8) {
                    ForEach(gridSlots) { slot in
                        switch slot {
                        case .app(let item):
                            appTileView(item: item)
                        case .addButton:
                            addCustomTileView
                        }
                    }
                }
            }
        }
        .animation(motion.motionAllowed ? .easeInOut(duration: 0.14) : nil, value: mergedApps.count >= 8)
        .onChange(of: device.deviceId) { resetDeviceState() }
        .onChange(of: device.endpointId) { resetDeviceState() }
        .task(id: "\(device.deviceId)-\(device.endpointId)-\(reachable)-\(autoRefreshOnAppear)-\(appsState.loading)") {
            if !reachable { sawOffline = true }
            if autoRefreshOnAppear && reachable && appsState.needsAutomaticRefresh(reconnected: sawOffline) {
                sawOffline = false
                onRefreshApps()
            }
        }
        .sheet(isPresented: $showAddSheet) {
            QuickLaunchAddAppSheet(isPresented: $showAddSheet, onSubmit: onAddCustomApp)
                .presentationDetents([.medium, .large])
        }
        .alert(
            "移除自定义应用",
            isPresented: Binding(
                get: { pendingRemoveItem != nil },
                set: { if !$0 { pendingRemoveItem = nil } }
            )
        ) {
            Button("取消", role: .cancel) {
                pendingRemoveItem = nil
            }
            Button("移除", role: .destructive) {
                if let target = pendingRemoveItem {
                    onRemoveCustomApp(target)
                }
                pendingRemoveItem = nil
            }
        } message: {
            Text("确定从常用应用中移除「\(pendingRemoveItem?.name ?? "")」吗？远端电脑上的原程序不受影响。")
        }
    }

    // MARK: - 标题行与 [⊞ 刷新应用] 胶囊

    private var sectionHeader: some View {
        HStack(spacing: 8) {
            Text("常用应用").font(.headline).foregroundStyle(colors.foreground)
            Spacer()

            Button(action: onRefreshApps) {
                HStack(spacing: 5) {
                    Image(systemName: "arrow.clockwise")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(colors.muted)
                        .rotationEffect(.degrees(appsState.loading && motion.motionAllowed ? 360 : 0))
                        .animation(
                            appsState.loading && motion.motionAllowed
                                ? .linear(duration: 0.8).repeatForever(autoreverses: false)
                                : nil,
                            value: appsState.loading
                        )

                    Text("刷新应用")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(colors.foreground)
                }
                .padding(.horizontal, 11)
                .frame(height: 30)
                .background(Capsule(style: .continuous).fill(colors.surface))
                .overlay(Capsule(style: .continuous).strokeBorder(colors.border, lineWidth: 1))
                .frame(minHeight: 48)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(appsState.loading)
            .accessibilityLabel("刷新远端应用列表")
        }
    }

    // MARK: - 顶部拼音 / 首字母 / 窗口标题搜索框

    private var searchBar: some View {
        let shape = RoundedRectangle(cornerRadius: 8, style: .continuous)

        return HStack(spacing: 8) {
            Image(systemName: "magnifyingglass")
                .font(.system(size: 14, weight: .medium))
                .foregroundStyle(colors.muted)
                .padding(.leading, 12)

            TextField("搜索应用", text: $searchQuery)
                .font(.system(size: 14))
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.search)
                .focused($isSearchFieldFocused)
                .onSubmit {
                    isSearchFieldFocused = false
                }
                .foregroundStyle(colors.foreground)
                .frame(minHeight: 48)

            if !searchQuery.isEmpty {
                Button {
                    searchQuery = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .font(.system(size: 15))
                        .foregroundStyle(colors.subtle)
                        .frame(width: 48, height: 48)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("清空应用搜索词")
            }
        }
        .background(shape.fill(colors.surface))
        .overlay(shape.strokeBorder(colors.borderStrong, lineWidth: 1))
    }

    private var statusHint: String? {
        if !reachable { return "设备离线，可管理自定义路径" }
        if let error = appsState.errorMessage { return "\(error) · 点击刷新应用重试" }
        if mergedApps.isEmpty && !appsState.loading && !autoRefreshOnAppear && !appsState.hasLoadedOnce { return "点击「刷新应用」验证后加载电脑应用" }
        if mergedApps.isEmpty && appsState.hasLoadedOnce { return "未发现应用" }
        return nil
    }

    private var emptySearchMatchBanner: some View {
        let shape = RoundedRectangle(cornerRadius: 8, style: .continuous)
        return HStack(spacing: 8) {
            Text("未找到匹配「\(trimmedSearchQuery)」的应用")
                .font(.system(size: 12))
                .foregroundStyle(colors.muted)
                .frame(maxWidth: .infinity, alignment: .leading)

            Button {
                searchQuery = ""
                isSearchFieldFocused = false
            } label: {
                Text("清空搜索")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(colors.accent)
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
                    .padding(.horizontal, 10)
                    .frame(minHeight: 48)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
        }
        .padding(.leading, 12)
        .padding(.trailing, 4)
        .background(shape.fill(colors.surface))
        .overlay(shape.strokeBorder(colors.border, lineWidth: 1))
    }

    // MARK: - 10 类渐变应用磁贴（运行中置顶绿点徽标）与末尾添加瓦片

    /// 点击启动，长按保留本地路径的离线管理能力。
    private func appTileView(item: RemoteAppItem) -> some View {
        let iconColors = colors.remoteAppIconColors(category: item.category)
        let shape = RoundedRectangle(cornerRadius: 8)
        return Button { onLaunchApp(item) } label: {
            HStack(spacing: 8) {
                ZStack {
                    if appsState.launchingAppKey == item.stableKey { ProgressView().tint(iconColors.foreground) }
                    else { Image(systemName: symbolName(for: item.category)).foregroundStyle(iconColors.foreground) }
                }
                .frame(width: 32, height: 32)
                .background(iconColors.background, in: shape)
                .overlay(alignment: .topTrailing) {
                    if item.isRunning && reachable { Circle().fill(colors.successDot).frame(width: 8, height: 8)
                        .overlay(Circle().strokeBorder(colors.surface, lineWidth: 1)).accessibilityLabel("运行中") }
                }
                Text(item.name).font(.subheadline).foregroundStyle(colors.foreground).lineLimit(2)
                Spacer(minLength: 0)
            }
            .opacity(reachable ? 1 : 0.56)
            .padding(.horizontal, 9).frame(maxWidth: .infinity, minHeight: 52)
            .background(colors.surface, in: shape)
            .overlay(shape.strokeBorder(colors.border, lineWidth: 1)).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .contextMenu {
            Button {
                onLaunchApp(item)
            } label: {
                Label(item.isRunning ? "切至前台并连接桌面" : "启动并连接桌面", systemImage: "play.fill")
            }

            if let firstWindow = item.windowTitles.first, !firstWindow.isEmpty {
                Text("当前窗口：\(firstWindow)")
            }

            if item.isCustom {
                Button(role: .destructive) {
                    pendingRemoveItem = item
                } label: {
                    Label("移除自定义应用", systemImage: "trash")
                }
            }
        }
    }

    /// 搜索、重连标记和待删除对象都属于当前设备，复用网格时需一并释放。
    private func resetDeviceState() {
        isSearchFieldFocused = false
        searchQuery = ""
        sawOffline = false
        showAddSheet = false
        pendingRemoveItem = nil
    }

    private var addCustomTileView: some View {
        Button {
            showAddSheet = true
        } label: {
            HStack(spacing: 8) {
                Image(systemName: "plus")
                    .frame(width: 32, height: 32)
                    .background(colors.surfaceSubtle, in: RoundedRectangle(cornerRadius: 8))
                Text("添加应用")
            }
            .font(.subheadline).foregroundStyle(colors.muted)
            .padding(.horizontal, 9).frame(maxWidth: .infinity, minHeight: 52, alignment: .leading)
            .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(colors.border, lineWidth: 1))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("添加自定义应用")
    }

    private func symbolName(for category: RemoteAppCategory) -> String {
        switch category {
        case .browser: "globe"
        case .shell: "terminal.fill"
        case .codeIde: "chevron.left.forwardslash.chevron.right"
        case .game: "gamecontroller.fill"
        case .fileExplorer: "folder.fill"
        case .officeDoc: "doc.text.fill"
        case .mediaCreative: "play.rectangle.fill"
        case .chatSocial: "bubble.left.and.bubble.right.fill"
        case .systemTool: "slider.horizontal.3"
        case .genericApp: "square.grid.2x2.fill"
        }
    }
}
#endif
