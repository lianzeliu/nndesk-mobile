// @author kongweiguang
#if canImport(SwiftUI) && canImport(UIKit)
import NnDeskIOSCore
import NnDeskIOSPlatform
import SwiftUI
import UniformTypeIdentifiers

/// 惰性诊断日志分享载荷：仅在用户点击 `ShareLink` 时才在主线程按需导出脱敏日志，
/// 彻底避免 SwiftUI 每次表单输入重绘 `body` 时重复跨 FFI 抓取并拷贝整段诊断日志。
struct LazyDiagnosticLogPayload: Transferable {
    let exportLog: @MainActor @Sendable () -> String

    static var transferRepresentation: some TransferRepresentation {
        DataRepresentation(exportedContentType: .plainText) { payload in
            let text = await MainActor.run { payload.exportLog() }
            return Data(text.utf8)
        }
    }
}

/// Tab 3「我的」页第 3 分组「网络、链路白话诊断与日志导出」卡片：
/// - 自建服务器访问密钥保存；
/// - 白话链路智能诊断卡片（活跃远控会话存在时执行端到端诊断，否则免凭据执行本机 NAT/IPv6/TUN 体检）+ **`[复制代理规则]`** / **`[复制 AI 排障提示词]`**；
/// - 本机主控节点标识一键复制与 `ShareLink` 惰性脱敏诊断日志导出。
@MainActor
struct ProfileDiagnosticsSectionView: View {
    @Environment(\.nnDeskColors) private var colors

    @Bindable var container: AppContainer
    @Binding var accessKeyDraft: String
    let onCommitAccessKey: (Bool) -> Void

    private var store: ConsoleStore {
        container.consoleStore
    }

    private var activeDiagnosis: LinkDiagnosisSnapshot? {
        if container.hasActiveSession, let sessionDiag = container.sessionStore.linkDiagnosis {
            return sessionDiag
        }
        return store.localLinkDiagnosis
    }

    private var isDiagnosing: Bool {
        container.sessionStore.isDiagnosingLink || store.isDiagnosingLocalLink
    }

    private var activeDiagnosisError: String? {
        if container.hasActiveSession, let err = container.sessionStore.linkDiagnosisError {
            return err
        }
        return store.localLinkDiagnosisError
    }

    var body: some View {
        let cardShape = RoundedRectangle(cornerRadius: 12, style: .continuous)
        let fieldShape = RoundedRectangle(cornerRadius: 8, style: .continuous)
        let currentStore = store
        let endpointReady = !currentStore.localEndpointId.isEmpty

        return VStack(alignment: .leading, spacing: 12) {
            Text("网络与诊断")
                .font(.system(size: 16, weight: .semibold))
                .foregroundStyle(colors.foreground)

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
                        onCommitAccessKey(true)
                    }

                Button {
                    onCommitAccessKey(true)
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

            LinkDiagnosisCardView(
                title: container.hasActiveSession ? "会话链路诊断" : "本机网络体检",
                diagnosis: activeDiagnosis,
                isDiagnosing: isDiagnosing,
                errorMessage: activeDiagnosisError,
                compactInDrawer: false,
                onRunDiagnosis: {
                    Task {
                        if container.hasActiveSession {
                            await container.sessionStore.runSessionLinkDiagnosis()
                        } else {
                            await store.runLocalLinkDiagnosis()
                        }
                    }
                },
                onCopiedFeedback: { msg in
                    container.showToast(msg, style: .success)
                }
            )

            Rectangle()
                .fill(colors.border)
                .frame(height: 1)

            Button {
                guard endpointReady else { return }
                IosPasteboardBridge.writePlainText(store.localEndpointId)
                container.showToast("已复制本机主控节点标识", style: .success)
            } label: {
                HStack {
                    VStack(alignment: .leading, spacing: 3) {
                        Text("本机主控节点标识（点击复制）")
                            .font(.system(size: 14, weight: .medium))
                            .foregroundStyle(colors.foreground)

                        Text(endpointReady ? shortenEndpointPreview(store.localEndpointId) : "正在初始化加密节点密钥…")
                            .font(.system(size: 12, design: .monospaced))
                            .foregroundStyle(colors.subtle)
                            .lineLimit(1)
                    }

                    Spacer()

                    Text("复制")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(endpointReady ? colors.accent : colors.subtle)
                }
                .frame(minHeight: 48)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(!endpointReady)

            ShareLink(
                item: LazyDiagnosticLogPayload { [weak currentStore] in
                    currentStore?.exportDiagnosticLogs() ?? ""
                },
                preview: SharePreview("nnDesk iOS 诊断日志")
            ) {
                HStack(spacing: 6) {
                    Image(systemName: "square.and.arrow.up")
                        .font(.system(size: 14, weight: .medium))
                    Text("导出并分享诊断日志")
                        .font(.system(size: 14, weight: .medium))
                }
                .foregroundStyle(colors.foreground)
                .frame(maxWidth: .infinity, minHeight: 48)
                .background(fieldShape.fill(colors.surface))
                .overlay(fieldShape.strokeBorder(colors.borderStrong, lineWidth: 1))
                .contentShape(fieldShape)
            }
            .buttonStyle(.plain)
        }
        .padding(16)
        .background(cardShape.fill(colors.surface))
        .overlay(cardShape.strokeBorder(colors.border, lineWidth: 1))
    }

    private func shortenEndpointPreview(_ raw: String) -> String {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.count > 16 else { return trimmed }
        return "\(trimmed.prefix(8))…\(trimmed.suffix(6))"
    }
}
#endif
