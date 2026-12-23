// @author kongweiguang

import Foundation

// MARK: - 「远程协助」口令拆填与「我的」自建服账号/偏好持久化扩展

extension ConsoleStore {
    public func updateAssistTicketDraft(_ raw: String) {
        assistTicketDraft = raw
        assistError = nil
        let parsed = backend?.parseAssistInput(raw) ?? AssistTicketParser.parse(raw)
        assistParsed = parsed
        if let pin = parsed.extractedPin, !pin.isEmpty {
            if let normTicket = parsed.normalizedTicket {
                assistTicketDraft = normTicket
            }
            assistCredentialDraft = AssistTicketParser.formatPinDisplay(pin)
            onToast?("已自动识别连接票据与验证码", .success)
        }
    }

    public func updateAssistCredentialDraft(_ raw: String) {
        assistCredentialDraft = raw
        assistError = nil
    }

    @discardableResult
    public func applyPastedAssistText(_ raw: String) -> Bool {
        let parsed = backend?.parseAssistInput(raw) ?? AssistTicketParser.parse(raw)
        assistParsed = parsed
        guard parsed.valid, let ticket = parsed.normalizedTicket ?? parsed.endpointId else {
            assistTicketDraft = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            assistError = parsed.errorMessage ?? "未识别到有效的分享口令"
            return false
        }
        assistTicketDraft = ticket
        if let pin = parsed.extractedPin, !pin.isEmpty {
            assistCredentialDraft = AssistTicketParser.formatPinDisplay(pin)
            onToast?("已自动识别连接票据与验证码", .success)
        } else {
            onToast?("已识别连接票据，请输入验证码", .info)
        }
        assistError = nil
        return true
    }

    public func applyRecentPeer(_ peer: RecentPeerItem) {
        assistTicketDraft = peer.ticketOrId
        assistParsed = backend?.parseAssistInput(peer.ticketOrId) ?? AssistTicketParser.parse(peer.ticketOrId)
        assistError = nil
    }

    public func toggleRecentPeerStar(endpointId: String) {
        guard let backend, let peer = recentPeers.first(where: { $0.endpointId == endpointId }) else { return }
        if let list = try? backend.saveRecentPeer(
            endpointId: peer.endpointId,
            displayName: peer.displayName,
            ticketOrId: peer.ticketOrId,
            os: peer.os,
            starred: !peer.starred
        ) {
            recentPeers = list
        }
    }

    public func removeRecentPeer(endpointId: String) {
        guard let backend else { return }
        if let list = try? backend.removeRecentPeer(endpointId: endpointId) {
            recentPeers = list
        }
    }

    public func clearRecentPeers() {
        try? backend?.clearRecentPeers()
        recentPeers = []
    }

    func buildAssistConnectRequest(maxScreenFps: Int32) -> SessionConnectRequest? {
        let ticket = assistTicketDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !ticket.isEmpty else {
            assistError = "请输入伙伴电脑的 nnd1: 票据或节点 ID"
            return nil
        }
        let resolvedAuth = ConnectionAuthKind.resolve(
            sameAccountTrusted: false,
            rawCredential: assistCredentialDraft
        )
        guard !resolvedAuth.normalizedCredential.isEmpty else {
            assistError = "请输入 6 位临时验证码或无人值守密码"
            return nil
        }
        let parsed = backend?.parseAssistInput(ticket) ?? AssistTicketParser.parse(ticket)
        return SessionConnectRequest(
            ticketOrEndpoint: parsed.normalizedTicket ?? ticket,
            deviceName: parsed.deviceName ?? "伙伴电脑",
            directAddrs: parsed.directAddrs,
            relayUrl: parsed.relayUrl,
            authKind: resolvedAuth.kind,
            credential: resolvedAuth.normalizedCredential,
            initialInteractionMode: settings.defaultInteractionMode,
            qualityPreset: settings.defaultQualityPreset,
            targetFps: Int32(settings.defaultTargetFps),
            audioEnabled: settings.audioEnabled,
            maxScreenFps: maxScreenFps
        )
    }

    func setAssistConnecting(_ v: Bool) { isConnectingAssist = v }
    func setAssistError(_ err: String?) { assistError = err }

    func recordRecentAssistConnection(from req: SessionConnectRequest) {
        guard let backend else { return }
        let ep = assistParsed.endpointId ?? req.ticketOrEndpoint
        if let list = try? backend.saveRecentPeer(
            endpointId: ep,
            displayName: req.deviceName,
            ticketOrId: req.ticketOrEndpoint,
            os: assistParsed.os,
            starred: nil
        ) {
            recentPeers = list
        }
    }

    // MARK: - 自建服账号与设置持久化

    public func probeServer() async {
        guard let backend else { return }
        let url = serverUrlDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !url.isEmpty else {
            accountError = "请填写自建服务器地址"
            return
        }
        isProbingServer = true
        accountError = nil
        defer { isProbingServer = false }
        do {
            serverProbe = try await backend.probeServer(serverUrl: url)
        } catch {
            serverProbe = nil
            accountError = LiveRustTypeMappers.describeError(error)
        }
    }

    public func loginAccount() async -> Bool {
        await performAccountAuth(isRegister: false)
    }

    public func registerAccount() async -> Bool {
        await performAccountAuth(isRegister: true)
    }

    public func syncAccountDevices() async {
        guard let backend, account.signedIn else { return }
        isAccountBusy = true
        accountError = nil
        defer { isAccountBusy = false }
        do {
            devices = try await backend.syncAccountDevices()
            account = backend.accountSnapshot()
            onToast?("已同步 \(account.syncedHostCount) 台受控电脑", .success)
        } catch {
            accountError = LiveRustTypeMappers.describeError(error)
        }
    }

    public func logoutAccount() async -> Bool {
        guard let backend else { return false }
        isAccountBusy = true
        defer { isAccountBusy = false }
        do {
            try await backend.logoutAccount()
            account = backend.accountSnapshot()
            devices = (try? backend.listDevices()) ?? []
            passwordDraft = ""
            onToast?("已安全退出并解绑免密凭证", .info)
            return true
        } catch {
            // 登录后同步失败时会话已建立：刷新账号态并保留错误，不假装未登录。
            account = backend.accountSnapshot()
            devices = (try? backend.listDevices()) ?? devices
            accountError = LiveRustTypeMappers.describeError(error)
            return false
        }
    }

    public func updateSettings(_ mutate: (inout AppPreferences) -> Void) {
        var draft = settings
        mutate(&draft)
        guard let backend else {
            settings = draft
            return
        }
        do {
            settings = try backend.saveSettings(draft)
        } catch {
            // 保存失败不应用草稿，避免界面与落盘不一致；明确提示。
            onToast?("设置保存失败：\(LiveRustTypeMappers.describeError(error))", .error)
        }
    }


    private func performAccountAuth(isRegister: Bool) async -> Bool {
        guard let backend else { return false }
        let url = serverUrlDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        let user = usernameDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !url.isEmpty, !user.isEmpty, !passwordDraft.isEmpty else {
            accountError = "请完整填写服务器地址、用户名与密码"
            return false
        }
        isAccountBusy = true
        accountError = nil
        defer { isAccountBusy = false }
        do {
            if isRegister {
                let invite = inviteCodeDraft.trimmingCharacters(in: .whitespacesAndNewlines)
                account = try await backend.registerAccount(
                    serverUrl: url,
                    username: user,
                    password: passwordDraft,
                    inviteCode: invite.isEmpty ? nil : invite
                )
            } else {
                account = try await backend.loginAccount(serverUrl: url, username: user, password: passwordDraft)
            }
            devices = (try? backend.listDevices()) ?? []
            passwordDraft = ""
            onToast?("登录成功，已同步 \(account.syncedHostCount) 台受控电脑", .success)
            return true
        } catch {
            accountError = LiveRustTypeMappers.describeError(error)
            return false
        }
    }
}
