// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import NnDeskIOSCore
import SwiftUI

/// Tab 3「我的」与设置页：
/// - 自建 `nndesk-server` 登录/注册/连通测速/一键同步/二次确认登出吊销凭证；
/// - 外观主题、减动效、默认操控模式与远控会话偏好；
/// - 点击一键复制本机主控标识与 `ShareLink` 导出诊断日志。
@MainActor
public struct ProfileSettingsTabView: View {
    @Environment(\.nnDeskColors) private var colors

    @Bindable private var container: AppContainer

    @State private var isRegisterMode: Bool = false
    @State private var showLogoutConfirm: Bool = false
    @State private var accessKeyDraft: String = ""

    public init(container: AppContainer) {
        self.container = container
    }

    private var store: ConsoleStore {
        container.consoleStore
    }

    /// 仅在提交/失焦/离开页面时将访问密钥落盘，避免逐字输入触发高频 FFI 阻塞主线程。
    private func commitAccessKeyDraft(showFeedback: Bool = false) {
        let desired = accessKeyDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard store.settings.accessKey != desired else {
            if showFeedback {
                container.showToast("访问密钥已生效", style: .info)
            }
            return
        }
        store.updateSettings { prefs in
            prefs.accessKey = desired
        }
        if showFeedback {
            container.showToast(desired.isEmpty ? "已清除访问密钥" : "已保存访问密钥", style: .success)
        }
    }

    public var body: some View {
        ScrollView {
            VStack(spacing: 14) {
                accountSyncCard
                interactionPreferencesCard
                ProfileNetworkSectionView(container: container)

                Text("nnDesk iOS v\(store.appVersion)")
                    .font(.system(size: 12))
                    .foregroundStyle(colors.subtle)
                    .padding(.top, 4)
                    .padding(.bottom, 8)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 14)
        }
        .onAppear {
            accessKeyDraft = store.settings.accessKey
        }
        .onDisappear {
            // 空草稿不自动提交，防止页面重建/后端未绑定时把已保存密钥清掉；
            // 清除密钥走「保存密钥」按钮显式操作。
            if !accessKeyDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                commitAccessKeyDraft()
            }
        }
        .onChange(of: store.settings.accessKey) { _, persisted in
            if persisted != accessKeyDraft {
                accessKeyDraft = persisted
            }
        }
        .alert("退出登录并吊销凭证", isPresented: $showLogoutConfirm) {
            Button("取消", role: .cancel) {}
            Button("退出登录", role: .destructive) {
                Task {
                    _ = await store.logoutAccount()
                }
            }
        } message: {
            Text("退出后将立即通知服务端吊销本台 iOS 设备的同账号免密信任凭证，后续连接需重新验证。")
        }
    }

    // MARK: - 1. 自建服务器与账号同步卡

    private var accountSyncCard: some View {
        let cardShape = RoundedRectangle(cornerRadius: 12, style: .continuous)
        let fieldShape = RoundedRectangle(cornerRadius: 8, style: .continuous)

        return VStack(alignment: .leading, spacing: 12) {
            Text("自建服务器与账号同步")
                .font(.system(size: 16, weight: .semibold))
                .foregroundStyle(colors.foreground)

            if store.account.signedIn {
                VStack(alignment: .leading, spacing: 5) {
                    Text(store.account.username ?? "已登录用户")
                        .font(.system(size: 16, weight: .bold))
                        .foregroundStyle(colors.foreground)

                    Text(store.account.serverUrl)
                        .font(.system(size: 12, design: .monospaced))
                        .foregroundStyle(colors.muted)
                        .lineLimit(1)

                    Text(store.account.displaySyncStatusLine)
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(store.account.isLegacyServerMode ? colors.warning : colors.success)
                        .fixedSize(horizontal: false, vertical: true)

                    if store.account.isLegacyServerMode {
                        Text("服务端版本偏旧，暂不支持同账号免密直连；升级 nndesk-server 至 v0.1.1+ 后点击「立即同步」即可开启。")
                            .font(.system(size: 11))
                            .foregroundStyle(colors.muted)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(fieldShape.fill(colors.surfaceSubtle))
                .overlay(fieldShape.strokeBorder(colors.border, lineWidth: 1))


                HStack(spacing: 8) {
                    SecureField("访问密钥", text: $accessKeyDraft)
                        .font(.system(size: 13, design: .monospaced))
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .foregroundStyle(colors.foreground)
                        .padding(.horizontal, 12)
                        .frame(minHeight: 48)
                        .background(fieldShape.fill(colors.surfaceSubtle))
                        .overlay(fieldShape.strokeBorder(colors.borderStrong, lineWidth: 1))
                        .onSubmit {
                            commitAccessKeyDraft(showFeedback: true)
                        }

                    Button {
                        commitAccessKeyDraft(showFeedback: true)
                    } label: {
                        Text("保存密钥")
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(colors.accent)
                            .padding(.horizontal, 12)
                            .frame(minHeight: 48)
                            .background(fieldShape.fill(colors.surface))
                            .overlay(fieldShape.strokeBorder(colors.borderStrong, lineWidth: 1))
                            .contentShape(fieldShape)
                    }
                    .buttonStyle(.plain)
                }

                HStack(spacing: 10) {
                    OutlineActionButton(
                        title: store.isAccountBusy ? "同步中…" : "立即同步",
                        systemImage: "arrow.triangle.2.circlepath",
                        isDisabled: store.isAccountBusy
                    ) {
                        commitAccessKeyDraft()
                        Task {
                            await store.syncAccountDevices()
                        }
                    }

                    OutlineActionButton(
                        title: "退出登录",
                        isDanger: true,
                        isDisabled: store.isAccountBusy
                    ) {
                        showLogoutConfirm = true
                    }
                }
            } else {
                HStack(spacing: 8) {
                    TextField(
                        "自建服务器地址（如 http://192.168.1.10:8080）",
                        text: Binding(
                            get: { store.serverUrlDraft },
                            set: { store.serverUrlDraft = $0 }
                        )
                    )
                    .font(.system(size: 13, design: .monospaced))
                    .keyboardType(.URL)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .foregroundStyle(colors.foreground)
                    .padding(.horizontal, 12)
                    .frame(minHeight: 48)
                    .background(fieldShape.fill(colors.surfaceSubtle))
                    .overlay(fieldShape.strokeBorder(colors.borderStrong, lineWidth: 1))

                    Button {
                        commitAccessKeyDraft()
                        Task {
                            await store.probeServer()
                        }
                    } label: {
                        Text(store.isProbingServer ? "测速中" : "测试连通")
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(store.isProbingServer ? colors.subtle : colors.accent)
                            .padding(.horizontal, 12)
                            .frame(minHeight: 48)
                            .background(fieldShape.fill(colors.surface))
                            .overlay(fieldShape.strokeBorder(colors.borderStrong, lineWidth: 1))
                            .contentShape(fieldShape)
                    }
                    .buttonStyle(.plain)
                    .disabled(store.isProbingServer || store.serverUrlDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }


                HStack(spacing: 8) {
                    SecureField("访问密钥", text: $accessKeyDraft)
                        .font(.system(size: 13, design: .monospaced))
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .foregroundStyle(colors.foreground)
                        .padding(.horizontal, 12)
                        .frame(minHeight: 48)
                        .background(fieldShape.fill(colors.surfaceSubtle))
                        .overlay(fieldShape.strokeBorder(colors.borderStrong, lineWidth: 1))
                        .onSubmit {
                            commitAccessKeyDraft(showFeedback: true)
                        }

                    Button {
                        commitAccessKeyDraft(showFeedback: true)
                    } label: {
                        Text("保存密钥")
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(colors.accent)
                            .padding(.horizontal, 12)
                            .frame(minHeight: 48)
                            .background(fieldShape.fill(colors.surface))
                            .overlay(fieldShape.strokeBorder(colors.borderStrong, lineWidth: 1))
                            .contentShape(fieldShape)
                    }
                    .buttonStyle(.plain)
                }

                if let probe = store.serverProbe {
                    Text("连通正常 · \(probe.latencyMs) ms · v\(probe.serverVersion) · 中继 \(probe.relayStatus)")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(colors.success)
                }

                TextField(
                    "账号用户名",
                    text: Binding(
                        get: { store.usernameDraft },
                        set: { store.usernameDraft = $0 }
                    )
                )
                .font(.system(size: 14))
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .foregroundStyle(colors.foreground)
                .padding(.horizontal, 12)
                .frame(minHeight: 48)
                .background(fieldShape.fill(colors.surfaceSubtle))
                .overlay(fieldShape.strokeBorder(colors.borderStrong, lineWidth: 1))

                SecureField(
                    "登录密码",
                    text: Binding(
                        get: { store.passwordDraft },
                        set: { store.passwordDraft = $0 }
                    )
                )
                .font(.system(size: 14))
                .foregroundStyle(colors.foreground)
                .padding(.horizontal, 12)
                .frame(minHeight: 48)
                .background(fieldShape.fill(colors.surfaceSubtle))
                .overlay(fieldShape.strokeBorder(colors.borderStrong, lineWidth: 1))

                if let err = store.accountError, !err.isEmpty {
                    Text(err)
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(colors.danger)
                }

                PrimaryActionButton(
                    title: store.isAccountBusy
                        ? "正在验证…"
                        : (isRegisterMode ? "注册并同步电脑" : "登录并同步电脑"),
                    isLoading: store.isAccountBusy,
                    isDisabled: store.serverUrlDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ||
                        store.usernameDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ||
                        store.passwordDraft.isEmpty
                ) {
                    commitAccessKeyDraft()
                    Task {
                        _ = isRegisterMode ? await store.registerAccount() : await store.loginAccount()
                    }
                }

                HStack {
                    Text("不登录账号也可使用口令协助")
                        .font(.system(size: 12))
                        .foregroundStyle(colors.subtle)

                    Spacer()

                    Button {
                        isRegisterMode.toggle()
                    } label: {
                        Text(isRegisterMode ? "已有账号？去登录" : "注册新账号")
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(colors.accent)
                            .frame(minHeight: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .padding(16)
        .background(cardShape.fill(colors.surface))
        .overlay(cardShape.strokeBorder(colors.border, lineWidth: 1))
    }

    // MARK: - 2. 远控与交互默认偏好卡

    private var interactionPreferencesCard: some View {
        let cardShape = RoundedRectangle(cornerRadius: 12, style: .continuous)

        return VStack(alignment: .leading, spacing: 12) {
            Text("远控与交互偏好")
                .font(.system(size: 16, weight: .semibold))
                .foregroundStyle(colors.foreground)

            VStack(alignment: .leading, spacing: 6) {
                Text("外观主题")
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(colors.muted)

                SegmentedPreferencePicker(
                    items: NnDeskThemeMode.allCases,
                    selected: store.settings.themeMode,
                    label: \.displayTitle
                ) { nextMode in
                    store.updateSettings { $0.themeMode = nextMode }
                }
            }

            VStack(alignment: .leading, spacing: 6) {
                Text("默认操控模式")
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(colors.muted)

                SegmentedPreferencePicker(
                    items: [SessionInteractionMode.mousePointer, .directTouch, .touchScroll],
                    selected: store.settings.defaultInteractionMode == .viewOnly ? .mousePointer : store.settings.defaultInteractionMode,
                    label: \.displayTitle
                ) { mode in
                    store.updateSettings { $0.defaultInteractionMode = mode }
                }
            }

            Rectangle()
                .fill(colors.border)
                .frame(height: 1)

            PreferenceToggleRow(
                title: "进入远控自动横屏",
                subtitle: "连接桌面后自动旋转横屏全画幅，退出恢复竖屏",
                isOn: Binding(
                    get: { store.settings.defaultLandscape },
                    set: { val in store.updateSettings { $0.defaultLandscape = val } }
                )
            )

            PreferenceToggleRow(
                title: "进入远控默认开启声音",
                subtitle: "连接成功后实时播放被控电脑超低延迟 Opus 音频",
                isOn: Binding(
                    get: { store.settings.audioEnabled },
                    set: { val in store.updateSettings { $0.audioEnabled = val } }
                )
            )

            PreferenceToggleRow(
                title: "聚焦口令框自动识别剪贴板",
                subtitle: "仅在主动点按聚焦连接框时读取一次，绝不后台静默轮询",
                isOn: Binding(
                    get: { store.settings.autoReadClipboardAssist },
                    set: { val in store.updateSettings { $0.autoReadClipboardAssist = val } }
                )
            )

            PreferenceToggleRow(
                title: "减少动态效果",
                subtitle: "关闭页面与面板过渡动画，采用瞬时切换",
                isOn: Binding(
                    get: { store.settings.reduceMotion },
                    set: { val in store.updateSettings { $0.reduceMotion = val } }
                )
            )
        }
        .padding(16)
        .background(cardShape.fill(colors.surface))
        .overlay(cardShape.strokeBorder(colors.border, lineWidth: 1))
    }
}
#endif
