// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import NnDeskIOSCore
import NnDeskIOSPlatform
import SwiftUI

/// 非同账号且尚无活跃会话时，详情页挂起等待用户输入验证码/密码后再执行的受保护动作。
public enum PendingAuthenticatedDeviceAction: Identifiable, Equatable, Sendable {
    case enterDesktop(viewOnly: Bool)
    case launchApp(RemoteAppItem)
    case openTool(StandaloneToolKind)
    case powerAction(RemotePowerActionKind)
    case refreshApps

    public var id: String {
        switch self {
        case .enterDesktop(let viewOnly):
            "desktop:\(viewOnly)"
        case .launchApp(let app):
            "app:\(app.stableKey)"
        case .openTool(let kind):
            "tool:\(kind.rawValue)"
        case .powerAction(let kind):
            "power:\(kind.rawValue)"
        case .refreshApps:
            "refresh_apps"
        }
    }

    /// 面向凭据弹窗标题与确认按钮的动作文案。
    public var actionTitle: String {
        switch self {
        case .enterDesktop(let viewOnly):
            viewOnly ? "进入观看模式" : "连接远程桌面"
        case .launchApp(let app):
            "启动「\(app.name)」"
        case .openTool(let kind):
            switch kind {
            case .fileTransfer: "打开文件传输"
            case .portForward: "打开端口映射"
            }
        case .powerAction(let kind):
            switch kind {
            case .lockScreen: "锁定远端桌面"
            case .signOut: "注销远端桌面会话"
            case .restart: "重启远端电脑"
            case .shutdown: "关闭远端电脑"
            case .sendCtrlAltDel: "发送安全组合键"
            }
        case .refreshApps:
            "同步应用列表"
        }
    }
}

/// 非同账号受控电脑轻量凭据输入面板：
/// 支持输入 6 位临时验证码（兼容 `847 291` 空格格式）或无人值守密码、一键粘贴剪贴板与明暗文切换。
@MainActor
public struct DeviceCredentialPromptSheet: View {
    @Environment(\.nnDeskColors) private var colors

    public let deviceName: String
    public let pendingAction: PendingAuthenticatedDeviceAction
    public let legacyServerMode: Bool
    @Binding public var credentialDraft: String
    public let onCancel: () -> Void
    public let onConfirm: (String) -> Void

    @State private var showPlainText: Bool = true
    @FocusState private var fieldFocused: Bool

    public init(
        deviceName: String,
        pendingAction: PendingAuthenticatedDeviceAction,
        legacyServerMode: Bool = false,
        credentialDraft: Binding<String>,
        onCancel: @escaping () -> Void,
        onConfirm: @escaping (String) -> Void
    ) {
        self.deviceName = deviceName
        self.pendingAction = pendingAction
        self.legacyServerMode = legacyServerMode
        self._credentialDraft = credentialDraft
        self.onCancel = onCancel
        self.onConfirm = onConfirm
    }

    private var trimmedCredential: String {
        credentialDraft.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    public var body: some View {
        let fieldShape = RoundedRectangle(cornerRadius: 8, style: .continuous)

        NavigationStack {
            VStack(alignment: .leading, spacing: 14) {
                Text(
                    legacyServerMode
                        ? "当前自建服务端版本偏旧，暂不支持同账号免密直连。请先输入「\(deviceName)」显示的 6 位临时验证码或无人值守密码以继续（升级服务端至 v0.1.1+ 后可免密）。"
                        : "「\(deviceName)」不属于当前同账号免密设备，请输入被控端显示的 6 位临时验证码或无人值守安全密码以继续。"
                )
                    .font(.system(size: 13))
                    .foregroundStyle(colors.muted)
                    .fixedSize(horizontal: false, vertical: true)

                HStack(spacing: 6) {
                    Group {
                        if showPlainText {
                            TextField("6 位临时验证码 或 无人值守密码", text: $credentialDraft)
                        } else {
                            SecureField("6 位临时验证码 或 无人值守密码", text: $credentialDraft)
                        }
                    }
                    .focused($fieldFocused)
                    .font(.system(size: 15, design: .monospaced))
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .foregroundStyle(colors.foreground)
                    .submitLabel(.go)
                    .onSubmit {
                        submitIfValid()
                    }

                    Button {
                        if let raw = IosPasteboardBridge.readPlainTextOnUserAction() {
                            let cleaned = raw.trimmingCharacters(in: .whitespacesAndNewlines)
                            if !cleaned.isEmpty {
                                credentialDraft = cleaned
                            }
                        }
                    } label: {
                        Image(systemName: "doc.on.clipboard")
                            .font(.system(size: 14, weight: .medium))
                            .foregroundStyle(colors.accent)
                            .frame(width: 48, height: 48)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("粘贴剪贴板验证码")

                    Button {
                        showPlainText.toggle()
                    } label: {
                        Image(systemName: showPlainText ? "eye.slash" : "eye")
                            .font(.system(size: 15))
                            .foregroundStyle(colors.muted)
                            .frame(width: 48, height: 48)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(showPlainText ? "隐藏连接凭据" : "显示连接凭据")
                }
                .padding(.leading, 12)
                .padding(.trailing, 4)
                .frame(minHeight: 48)
                .background(fieldShape.fill(colors.surfaceSubtle))
                .overlay(fieldShape.strokeBorder(fieldFocused ? colors.accent : colors.borderStrong, lineWidth: 1))

                PrimaryActionButton(
                    title: pendingAction.actionTitle,
                    isDisabled: trimmedCredential.isEmpty
                ) {
                    submitIfValid()
                }

                Spacer()
            }
            .padding(18)
            .background(colors.surface.ignoresSafeArea())
            .navigationTitle("验证连接凭据")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("取消", action: onCancel)
                }
            }
            .onAppear {
                fieldFocused = true
            }
        }
    }

    private func submitIfValid() {
        let value = trimmedCredential
        guard !value.isEmpty else { return }
        fieldFocused = false
        onConfirm(value)
    }
}
#endif
