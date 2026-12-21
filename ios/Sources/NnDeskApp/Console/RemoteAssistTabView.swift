// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import NnDeskIOSCore
import NnDeskIOSPlatform
import SwiftUI

/// Tab 2「远程协助」页：
/// - 单框智能口令识别拆填（支持带空格 `3+3` 分组 PIN 输入、用户主动粘贴触发防系统弹窗骚扰）；
/// - 最近连接流式胶囊（一键回填、星标收藏、移除单条、二次确认清空）；
@MainActor
public struct RemoteAssistTabView: View {
    @Environment(\.nnDeskColors) private var colors

    @Bindable private var container: AppContainer

    @State private var showCredentialPlain: Bool = true
    @State private var parseHintMessage: String?
    @State private var showClearRecentsConfirm: Bool = false
    @FocusState private var ticketFieldFocused: Bool
    @FocusState private var credentialFieldFocused: Bool
    @State private var checkedClipboardOnFocusOnce: Bool = false

    public init(container: AppContainer) {
        self.container = container
    }

    private var store: ConsoleStore {
        container.consoleStore
    }

    public var body: some View {
        ScrollView {
            VStack(spacing: 14) {
                smartAssistConnectCard

                if !store.recentPeers.isEmpty {
                    recentPeersSection
                }

            }
            .padding(.horizontal, 16)
            .padding(.vertical, 14)
        }
        .alert("清空最近连接", isPresented: $showClearRecentsConfirm) {
            Button("取消", role: .cancel) {}
            Button("清空", role: .destructive) {
                store.clearRecentPeers()
                container.showToast("已清空最近连接记录", style: .info)
            }
        } message: {
            Text("确定清除全部最近连接快捷记录吗？已保存在「设备」页的电脑不受影响。")
        }
    }

    // MARK: - 1. 焦点口令智能连接卡

    private var smartAssistConnectCard: some View {
        let cardShape = RoundedRectangle(cornerRadius: 12, style: .continuous)
        let fieldShape = RoundedRectangle(cornerRadius: 8, style: .continuous)
        let ticketEmpty = store.assistTicketDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty

        return VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("远控伙伴电脑")
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(colors.foreground)

                Spacer()

                Button {
                    handleManualClipboardPaste()
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "doc.on.clipboard")
                            .font(.system(size: 13, weight: .semibold))
                        Text("粘贴识别口令")
                            .font(.system(size: 13, weight: .semibold))
                    }
                    .foregroundStyle(colors.accent)
                    .padding(.horizontal, 10)
                    .frame(minHeight: 48)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }

            // 第 1 框：nnd1: 票据 / EndpointId / 整段口令
            HStack(spacing: 6) {
                TextField(
                    "粘贴完整分享口令 / nnd1:票据 / EndpointId",
                    text: Binding(
                        get: { store.assistTicketDraft },
                        set: { nextValue in
                            handleTicketDraftInput(nextValue)
                        }
                    )
                )
                .focused($ticketFieldFocused)
                .font(.system(size: 13, design: .monospaced))
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .foregroundStyle(colors.foreground)

                if !store.assistTicketDraft.isEmpty {
                    Button {
                        store.updateAssistTicketDraft("")
                        parseHintMessage = nil
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .font(.system(size: 16))
                            .foregroundStyle(colors.muted)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("清空连接凭证")
                }
            }
            .padding(.leading, 12)
            .padding(.trailing, 4)
            .frame(minHeight: 48)
            .background(fieldShape.fill(colors.surfaceSubtle))
            .overlay(
                fieldShape.strokeBorder(
                    ticketFieldFocused ? colors.accent : colors.borderStrong,
                    lineWidth: 1
                )
            )
            .onChange(of: ticketFieldFocused) { _, focused in
                guard focused,
                      !checkedClipboardOnFocusOnce,
                      store.assistTicketDraft.isEmpty,
                      store.settings.autoReadClipboardAssist
                else { return }
                checkedClipboardOnFocusOnce = true
                if let raw = IosPasteboardBridge.readPlainTextOnUserAction(),
                   store.applyPastedAssistText(raw)
                {
                    parseHintMessage = "已识别剪贴板口令并自动拆填"
                }
            }

            // 第 2 框：6 位临时验证码（3+3 分组核对）或无人值守密码
            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 6) {
                    Group {
                        if showCredentialPlain {
                            TextField(
                                "6 位临时验证码 或 无人值守密码",
                                text: Binding(
                                    get: { store.assistCredentialDraft },
                                    set: { store.updateAssistCredentialDraft($0) }
                                )
                            )
                        } else {
                            SecureField(
                                "6 位临时验证码 或 无人值守密码",
                                text: Binding(
                                    get: { store.assistCredentialDraft },
                                    set: { store.updateAssistCredentialDraft($0) }
                                )
                            )
                        }
                    }
                    .focused($credentialFieldFocused)
                    .font(.system(size: 15, design: .monospaced))
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .foregroundStyle(colors.foreground)

                    Button {
                        showCredentialPlain.toggle()
                    } label: {
                        Image(systemName: showCredentialPlain ? "eye.slash" : "eye")
                            .font(.system(size: 15))
                            .foregroundStyle(colors.muted)
                            .frame(width: 44, height: 44)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(showCredentialPlain ? "隐藏验证码" : "显示验证码")
                }
                .padding(.leading, 12)
                .padding(.trailing, 4)
                .frame(minHeight: 48)
                .background(fieldShape.fill(colors.surfaceSubtle))
                .overlay(fieldShape.strokeBorder(colors.borderStrong, lineWidth: 1))
            }

            if let hint = parseHintMessage, !hint.isEmpty {
                Text(hint)
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(colors.accent)
            }

            if let err = store.assistError, !err.isEmpty {
                Text(err)
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(colors.danger)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .fill(colors.dangerSoft)
                    )
            }

            PrimaryActionButton(
                title: store.isConnectingAssist ? "正在建立连接…" : "发起连接 →",
                isLoading: store.isConnectingAssist,
                isDisabled: ticketEmpty
            ) {
                ticketFieldFocused = false
                Task {
                    await container.startAssistSession()
                }
            }
        }
        .padding(16)
        .background(cardShape.fill(colors.surface))
        .overlay(cardShape.strokeBorder(colors.border, lineWidth: 1))
    }

    // MARK: - 2. 最近连接流式胶囊区

    private var recentPeersSection: some View {
        let cardShape = RoundedRectangle(cornerRadius: 12, style: .continuous)

        return VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("最近连接")
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(colors.foreground)

                Spacer()

                Button {
                    showClearRecentsConfirm = true
                } label: {
                    Text("清空")
                        .font(.system(size: 13))
                        .foregroundStyle(colors.muted)
                        .padding(.horizontal, 8)
                        .frame(minHeight: 48)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }

            FlowWrapLayout(horizontalSpacing: 8, verticalSpacing: 8) {
                ForEach(store.recentPeers) { peer in
                    recentPeerCapsule(peer: peer)
                }
            }
        }
        .padding(16)
        .background(cardShape.fill(colors.surface))
        .overlay(cardShape.strokeBorder(colors.border, lineWidth: 1))
    }

    private func recentPeerCapsule(peer: RecentPeerItem) -> some View {
        HStack(spacing: 4) {
            Button {
                store.applyRecentPeer(peer)
                parseHintMessage = "已回填「\(peer.displayName)」的连接标识"
            } label: {
                HStack(spacing: 5) {
                    if peer.starred {
                        Image(systemName: "star.fill")
                            .font(.system(size: 11))
                            .foregroundStyle(colors.warning)
                    }
                    Text(peer.displayName.isEmpty ? peer.shortEndpointId : peer.displayName)
                        .font(.system(size: 13, weight: .medium))
                        .foregroundStyle(colors.foreground)
                        .lineLimit(1)
                }
                .padding(.leading, 12)
                .padding(.trailing, 4)
                .frame(minHeight: 44)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            Menu {
                Button {
                    store.applyRecentPeer(peer)
                } label: {
                    Label("填入连接框", systemImage: "arrow.up.left")
                }

                Button {
                    store.toggleRecentPeerStar(endpointId: peer.endpointId)
                } label: {
                    Label(peer.starred ? "取消星标" : "设为星标", systemImage: peer.starred ? "star.slash" : "star")
                }

                Divider()

                Button(role: .destructive) {
                    store.removeRecentPeer(endpointId: peer.endpointId)
                } label: {
                    Label("移除记录", systemImage: "trash")
                }
            } label: {
                Image(systemName: "ellipsis.circle")
                    .font(.system(size: 14))
                    .foregroundStyle(colors.muted)
                    .frame(width: 34, height: 44)
                    .contentShape(Rectangle())
            }
        }
        .background(
            Capsule(style: .continuous)
                .fill(colors.surfaceSubtle)
        )
        .overlay(
            Capsule(style: .continuous)
                .strokeBorder(colors.borderStrong, lineWidth: 1)
        )
    }

    // MARK: - 剪贴板与输入智能拆填处理

    private func handleManualClipboardPaste() {
        guard let raw = IosPasteboardBridge.readPlainTextOnUserAction(), !raw.isEmpty else {
            parseHintMessage = "剪贴板为空或未检测到文本内容"
            return
        }
        if store.applyPastedAssistText(raw) {
            let hasPin = !(store.assistParsed.extractedPin?.isEmpty ?? true)
            parseHintMessage = hasPin
                ? "已从剪贴板自动识别连接票据与 6 位验证码"
                : "已识别连接目标，请补充验证码或直接发起连接"
        } else {
            parseHintMessage = "剪贴板中未检测到有效的 nnd1: 票据或节点标识"
        }
    }

    private func handleTicketDraftInput(_ nextValue: String) {
        let delta = nextValue.count - store.assistTicketDraft.count
        let looksCompositeShareText = delta >= 6 &&
            (nextValue.contains("\n") || nextValue.contains(" ") || nextValue.contains("nnd1:"))
        if looksCompositeShareText && store.applyPastedAssistText(nextValue) {
            let hasPin = !(store.assistParsed.extractedPin?.isEmpty ?? true)
            parseHintMessage = hasPin ? "已自动拆填连接票据与验证码" : "已识别连接票据"
            return
        }
        store.updateAssistTicketDraft(nextValue)
        parseHintMessage = nil
    }
}
#endif
