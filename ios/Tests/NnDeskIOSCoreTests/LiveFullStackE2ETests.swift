// @author kongweiguang

import Foundation
import XCTest
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
@testable import NnDeskIOSCore
@testable import NnDeskIOSMedia
@testable import NnDeskIOSPlatform

/// 门禁 3：跨语言真连 `nndesk-server` + `nndesk-desktop` 全栈端到端验收测试套件。
///
/// 激活条件：注入环境变量 `NNDESK_IOS_LIVE_E2E_SERVER_URL`（未设置时自动 `XCTSkip`，保持离线 `swift test` 零外部依赖）。
final class LiveFullStackE2ETests: XCTestCase {
    @MainActor
    func testIosControllerFullStackLiveClosedLoop() async throws {
        let env = ProcessInfo.processInfo.environment
        guard let rawServerURL = env["NNDESK_IOS_LIVE_E2E_SERVER_URL"]?.trimmingCharacters(in: .whitespacesAndNewlines),
              !rawServerURL.isEmpty
        else {
            throw XCTSkip("未设置 NNDESK_IOS_LIVE_E2E_SERVER_URL，跳过真机级全栈 E2E 联调测试")
        }

        let username = env["NNDESK_IOS_LIVE_E2E_USERNAME"] ?? "qa_ios_user"
        let password = env["NNDESK_IOS_LIVE_E2E_PASSWORD"] ?? "QaIosPass#2026"

        let workDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nndesk-ios-live-e2e-\(UUID().uuidString.prefix(8))", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: workDir) }

        let filesDir = workDir.appendingPathComponent("files", isDirectory: true).path
        let cacheDir = workDir.appendingPathComponent("cache", isDirectory: true).path
        let keyStore = InMemoryMasterKeyStorage()

        let liveBackend = try LiveRustMobileBackend(
            filesDir: filesDir,
            cacheDir: cacheDir,
            deviceName: "nnDesk iOS QA",
            masterKeyStorage: keyStore
        )
        XCTAssertEqual(liveBackend.clientOs(), "ios")

        let videoRenderer = SampleBufferVideoRendererEngine()
        let audioEngine = CoreAudioSessionEngine()
        let fileStreamer = SecurityScopedFileStreamer()
        let container = AppContainer(
            backend: liveBackend,
            videoRenderer: videoRenderer,
            audioEngine: audioEngine,
            fileStreamBridge: fileStreamer
        )
        defer {
            Task { @MainActor in
                await container.fileTransferStore.close()
                await container.sessionStore.disconnect(reason: "e2e_finished")
            }
        }

        // 1. 登录自建服上报信任并只读同步机器列表，校验 `/api/v1/machines`
        //    返回 `trusted_endpoint_ids` 含本机 ID（手机不注册设备行）
        if let accessKey = env["NNDESK_IOS_LIVE_E2E_ACCESS_KEY"], !accessKey.isEmpty {
            container.consoleStore.updateSettings { $0.accessKey = accessKey }
        }
        container.consoleStore.serverUrlDraft = rawServerURL
        container.consoleStore.usernameDraft = username
        container.consoleStore.passwordDraft = password

        var signedIn = await container.consoleStore.loginAccount()
        if !signedIn {
            signedIn = await container.consoleStore.registerAccount()
        }
        XCTAssertTrue(signedIn, "自建服务器登录/注册失败：\(container.consoleStore.accountError ?? "unknown")")

        let myEndpointId = liveBackend.localEndpointId()
        try await verifyServerTrustReported(
            serverURL: rawServerURL,
            username: username,
            password: password,
            expectedControllerEndpointId: myEndpointId
        )

        var hostDevice: DeviceItem?
        for _ in 0..<25 {
            await container.consoleStore.syncAccountDevices()
            if let found = container.consoleStore.savedDevices.first(where: { $0.status.isOnline && $0.sameAccountTrusted })
                ?? container.consoleStore.savedDevices.first(where: \.sameAccountTrusted)
            {
                hostDevice = found
                break
            }
            try await Task.sleep(for: .milliseconds(400))
        }
        let targetHost = try XCTUnwrap(hostDevice, "未同步到同账号受信任的桌面受控端主机")
        XCTAssertTrue(targetHost.sameAccountTrusted)

        // 2. 免 PIN 建立 `RemoteSessionStore` 远控会话
        await container.startDeviceSession(targetHost)
        XCTAssertTrue(
            container.sessionStore.snapshot.phase.isActiveOrConnecting,
            "免 PIN 建立远控会话失败：\(container.sessionStore.snapshot.lastError ?? "unknown")"
        )

        // 3. 验证实时接收 H.264/HEVC 视频帧并成功转换为 4 字节大端 AVCC/HVCC，且无锁浮点音频拉取正常
        for _ in 0..<60 where videoRenderer.renderedFrameCount == 0 {
            try await Task.sleep(for: .milliseconds(100))
        }
        XCTAssertGreaterThan(videoRenderer.renderedFrameCount, 0, "未收到远端桌面推送的有效 H.264/HEVC 视频帧")
        let conversion = try XCTUnwrap(videoRenderer.lastConversionSnapshot)
        XCTAssertGreaterThanOrEqual(conversion.lengthPrefixedPayload.count, 5)
        let firstNalLen = conversion.lengthPrefixedPayload.prefix(4).reduce(UInt32(0)) { ($0 << 8) | UInt32($1) }
        XCTAssertGreaterThan(firstNalLen, 0)
        XCTAssertLessThanOrEqual(Int(firstNalLen) + 4, conversion.lengthPrefixedPayload.count)

        let audioPulled = audioEngine.pullPlanarFramesForTesting(frameCount: 480)
        XCTAssertEqual(audioPulled.left.count, 480)
        XCTAssertEqual(audioPulled.right.count, 480)

        // 4. `FileTransferStore` 双向流式传输 + 中途取消后复用原 `TransferId` 真断点续传 + 哈希一致 + 零 `.nndpart` 残留
        await container.openSessionDrawerTool(.fileTransfer)
        XCTAssertTrue(container.fileTransferStore.isConnected, "文件传输连接失败：\(container.fileTransferStore.errorMessage ?? "")")

        let remoteTestDir = env["NNDESK_IOS_LIVE_E2E_REMOTE_DIR"] ?? workDir.appendingPathComponent("remote_sandbox").path
        try? FileManager.default.createDirectory(atPath: remoteTestDir, withIntermediateDirectories: true)
        await container.fileTransferStore.navigateTo(remoteTestDir)

        // 生成 12 MiB 随机确定性载荷测试上传中断后复用原 `transferId` 续传及再下载比对
        let payloadSize = 12 * 1024 * 1024
        var deterministicBytes = [UInt8](repeating: 0, count: payloadSize)
        for i in 0..<payloadSize {
            deterministicBytes[i] = UInt8((i &* 31 &+ 17) & 0xFF)
        }
        let uploadSourceData = Data(deterministicBytes)
        let localSourceFile = workDir.appendingPathComponent("ios_e2e_resume_12mb.bin")
        try uploadSourceData.write(to: localSourceFile)

        let rawUploadId = await container.fileTransferStore.enqueueUpload(localFilePath: localSourceFile.path)
        let uploadId = try XCTUnwrap(rawUploadId)
        // 短暂传输后主动取消再立即用 `retryTransfer` 原 ID 断点续传
        try await Task.sleep(for: .milliseconds(35))
        let midState = container.fileTransferStore.transfers.first { $0.transferId == uploadId }?.state
        if midState != .completed {
            container.fileTransferStore.cancelTransfer(uploadId)
            let rawRetriedId = await container.fileTransferStore.retryTransfer(uploadId)
            let retriedUploadId = try XCTUnwrap(rawRetriedId)
            XCTAssertEqual(retriedUploadId, uploadId, "断点续传必须严格复用原 TransferId")
        }

        try await waitForTransferCompleted(store: container.fileTransferStore, transferId: uploadId)

        // 刷新远端目录并将刚刚上传的文件下载回本地，验证双向完整性与零 `.nndpart` 孤儿
        await container.fileTransferStore.refreshDirectory()
        let uploadedRemoteEntry = try XCTUnwrap(
            container.fileTransferStore.entries.first { $0.name == "ios_e2e_resume_12mb.bin" }
        )
        let downloadDir = workDir.appendingPathComponent("downloads", isDirectory: true)
        let rawDownloadId = await container.fileTransferStore.enqueueDownload(uploadedRemoteEntry, destinationDirURL: downloadDir)
        let downloadId = try XCTUnwrap(rawDownloadId)
        try await waitForTransferCompleted(store: container.fileTransferStore, transferId: downloadId)

        let downloadedData = try Data(contentsOf: downloadDir.appendingPathComponent("ios_e2e_resume_12mb.bin"))
        XCTAssertEqual(downloadedData, uploadSourceData, "下载文件内容与上传源文件字节不一致")
        let uploadTaskDone = container.fileTransferStore.transfers.first { $0.transferId == uploadId }
        let downloadTaskDone = container.fileTransferStore.transfers.first { $0.transferId == downloadId }
        XCTAssertNotNil(uploadTaskDone?.blake3Hex)
        XCTAssertEqual(uploadTaskDone?.blake3Hex, downloadTaskDone?.blake3Hex, "上传与下载 BLAKE3 摘要必须 100% 一致")

        let downloadFiles = (try? FileManager.default.contentsOfDirectory(atPath: downloadDir.path)) ?? []
        XCTAssertFalse(downloadFiles.contains { $0.contains(".nndpart") || $0.hasSuffix(".part") })

        await container.exitActiveSession()
    }

    @MainActor
    private func waitForTransferCompleted(store: FileTransferStore, transferId: String) async throws {
        for _ in 0..<150 {
            if let task = store.transfers.first(where: { $0.transferId == transferId }) {
                if task.state == .completed {
                    XCTAssertTrue(task.blake3Verified, "传输完成但 BLAKE3 完整性标志未置位")
                    return
                }
                if task.state == .failed {
                    XCTFail("文件传输失败：\(task.errorMessage ?? "unknown")")
                    return
                }
            }
            try await Task.sleep(for: .milliseconds(100))
        }
        XCTFail("等待传输任务 \(transferId) 完成超时")
    }

    @MainActor
    private func verifyServerTrustReported(
        serverURL: String,
        username: String,
        password: String,
        expectedControllerEndpointId: String
    ) async throws {
        let base = serverURL.hasSuffix("/") ? String(serverURL.dropLast()) : serverURL
        let loginURL = try XCTUnwrap(URL(string: "\(base)/api/v1/auth/login"))
        var loginReq = URLRequest(url: loginURL)
        loginReq.httpMethod = "POST"
        loginReq.setValue("application/json", forHTTPHeaderField: "Content-Type")
        loginReq.httpBody = try JSONSerialization.data(withJSONObject: [
            "username": username,
            "password": password,
        ])
        let accessKey = ProcessInfo.processInfo.environment["NNDESK_IOS_LIVE_E2E_ACCESS_KEY"]
        if let accessKey, !accessKey.isEmpty {
            loginReq.setValue(accessKey, forHTTPHeaderField: "X-Access-Key")
        }
        let (loginData, _) = try await URLSession.shared.data(for: loginReq)
        let loginJson = try XCTUnwrap(JSONSerialization.jsonObject(with: loginData) as? [String: Any])
        let token = try XCTUnwrap(
            (loginJson["access_token"] as? String) ?? (loginJson["token"] as? String),
            "未能从登录响应提取 token"
        )

        let machinesURL = try XCTUnwrap(URL(string: "\(base)/api/v1/machines"))
        var machinesReq = URLRequest(url: machinesURL)
        machinesReq.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        if let accessKey, !accessKey.isEmpty {
            machinesReq.setValue(accessKey, forHTTPHeaderField: "X-Access-Key")
        }
        let (machinesData, _) = try await URLSession.shared.data(for: machinesReq)
        let rawBody = String(data: machinesData, encoding: .utf8) ?? ""
        XCTAssertTrue(
            rawBody.contains(expectedControllerEndpointId),
            "服务端 /api/v1/machines 的 trusted_endpoint_ids 未包含当前 iOS 主控节点 ID \(expectedControllerEndpointId)：\(rawBody)"
        )
    }
}
