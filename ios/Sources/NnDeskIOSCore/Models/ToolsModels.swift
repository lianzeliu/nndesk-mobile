// @author kongweiguang

import Foundation

// MARK: - 双向流式文件传输模型

/// 远端文件浏览器条目类型。
public enum RemoteFsEntryKind: String, Codable, Sendable {
    case drive
    case directory
    case file

    public var isFolderLike: Bool { self == .drive || self == .directory }
}

/// 文件列表排序规则（文件夹与盘符始终置顶）。
public enum FileSortOrder: String, CaseIterable, Codable, Sendable {
    case name
    case size
    case modifiedAt

    public var displayTitle: String {
        switch self {
        case .name: "按名称"
        case .size: "按大小"
        case .modifiedAt: "按修改时间"
        }
    }
}

/// 远端目录面包屑分段模型。
public struct FileBreadcrumbSegment: Identifiable, Equatable, Hashable, Sendable {
    public let title: String
    public let targetPath: String

    public var id: String { "\(title)::\(targetPath)" }

    public init(title: String, targetPath: String) {
        self.title = title
        self.targetPath = targetPath
    }
}

/// 远端目录单条文件/文件夹条目。
public struct RemoteFileEntry: Identifiable, Equatable, Hashable, Sendable {
    public let name: String
    public let path: String
    public let kind: RemoteFsEntryKind
    public let sizeBytes: Int64
    public let modifiedUnixSecs: Int64

    public var id: String { path }

    public init(
        name: String,
        path: String,
        kind: RemoteFsEntryKind,
        sizeBytes: Int64 = 0,
        modifiedUnixSecs: Int64 = 0
    ) {
        self.name = name
        self.path = path
        self.kind = kind
        self.sizeBytes = sizeBytes
        self.modifiedUnixSecs = modifiedUnixSecs
    }
}

/// 远端目录列举快照。
public struct RemoteDirectoryListing: Equatable, Sendable {
    public let path: String
    public let parent: String?
    public let entries: [RemoteFileEntry]

    public init(path: String = "", parent: String? = nil, entries: [RemoteFileEntry] = []) {
        self.path = path
        self.parent = parent
        self.entries = entries
    }
}

/// 文件传输方向。
public enum FileTransferDirection: String, Codable, Sendable {
    case upload
    case download
}

/// 文件传输任务状态。
public enum FileTransferTaskState: String, Codable, Sendable {
    case queued
    case inProgress
    case paused
    case verifying
    case completed
    case cancelled
    case failed

    public var isActive: Bool {
        switch self {
        case .queued, .inProgress, .verifying: true
        case .paused, .completed, .cancelled, .failed: false
        }
    }

    public var canRetry: Bool {
        self == .failed || self == .cancelled
    }
}

/// 单条文件传输任务实时状态。
public struct FileTransferTaskItem: Identifiable, Equatable, Sendable {
    public let transferId: String
    public let direction: FileTransferDirection
    public let fileName: String
    public let localPath: String
    public let remotePath: String
    public let totalBytes: Int64
    public let transferredBytes: Int64
    public let bytesPerSec: Int64
    public let progressRatio: Float
    public let state: FileTransferTaskState
    public let blake3Hex: String?
    public let blake3Verified: Bool
    public let errorMessage: String?

    public var id: String { transferId }

    /// 预估剩余完成秒数（进行中且速率大于 0 时返回）。
    public var estimatedRemainingSecs: Int? {
        guard state == .inProgress, bytesPerSec > 0, totalBytes > transferredBytes else {
            return nil
        }
        return Int((totalBytes - transferredBytes) / bytesPerSec)
    }

    public init(
        transferId: String,
        direction: FileTransferDirection,
        fileName: String,
        localPath: String,
        remotePath: String,
        totalBytes: Int64,
        transferredBytes: Int64,
        bytesPerSec: Int64 = 0,
        progressRatio: Float = 0,
        state: FileTransferTaskState = .queued,
        blake3Hex: String? = nil,
        blake3Verified: Bool = false,
        errorMessage: String? = nil
    ) {
        self.transferId = transferId
        self.direction = direction
        self.fileName = fileName
        self.localPath = localPath
        self.remotePath = remotePath
        self.totalBytes = totalBytes
        self.transferredBytes = transferredBytes
        self.bytesPerSec = bytesPerSec
        self.progressRatio = progressRatio
        self.state = state
        self.blake3Hex = blake3Hex
        self.blake3Verified = blake3Verified
        self.errorMessage = errorMessage
    }
}

// MARK: - 本地 TCP 端口映射模型

/// 端口映射隧道监听状态。
public enum PortTunnelState: String, Codable, Sendable {
    case starting
    case listening
    case stopped
    case error

    public var statusLabel: String {
        switch self {
        case .starting: "启动中"
        case .listening: "监听中"
        case .stopped: "已暂停"
        case .error: "异常"
        }
    }
}

/// 本地 `127.0.0.1` 端口可用性检测与推荐结果。
public struct LocalPortCheckResult: Equatable, Sendable {
    public let requestedPort: Int
    public let available: Bool
    public let suggestedPort: Int
    public let reason: String?

    public init(requestedPort: Int, available: Bool, suggestedPort: Int, reason: String? = nil) {
        self.requestedPort = requestedPort
        self.available = available
        self.suggestedPort = suggestedPort
        self.reason = reason
    }
}

/// 单条本地 TCP 端口映射隧道快照。
public struct PortForwardTunnelItem: Identifiable, Equatable, Hashable, Sendable {
    public let ruleId: String
    public var name: String
    public let bindHost: String
    public let localPort: Int
    public let remoteHost: String
    public let remotePort: Int
    public var enabled: Bool
    public var state: PortTunnelState
    public var activeConnections: Int
    public var totalConnections: Int64
    public var bytesTx: Int64
    public var bytesRx: Int64
    public var localUrlHint: String?
    public var lastError: String?

    public var id: String { ruleId }

    /// 本地一键复制地址（如 `127.0.0.1:5173`）。
    public var localEndpointText: String { "\(bindHost):\(localPort)" }

    public init(
        ruleId: String,
        name: String,
        bindHost: String = "127.0.0.1",
        localPort: Int,
        remoteHost: String = "127.0.0.1",
        remotePort: Int,
        enabled: Bool = true,
        state: PortTunnelState = .listening,
        activeConnections: Int = 0,
        totalConnections: Int64 = 0,
        bytesTx: Int64 = 0,
        bytesRx: Int64 = 0,
        localUrlHint: String? = nil,
        lastError: String? = nil
    ) {
        self.ruleId = ruleId
        self.name = name
        self.bindHost = bindHost
        self.localPort = localPort
        self.remoteHost = remoteHost
        self.remotePort = remotePort
        self.enabled = enabled
        self.state = state
        self.activeConnections = activeConnections
        self.totalConnections = totalConnections
        self.bytesTx = bytesTx
        self.bytesRx = bytesRx
        self.localUrlHint = localUrlHint
        self.lastError = lastError
    }
}

/// 格式化字节文件大小的可读纯函数（供文件传输与端口映射流量统计共用）。
public enum ByteSizeFormatter {
    /// 将字节数格式化为紧凑人类可读字符串（如 `31.4 MB`、`840 KB`）。
    public static func format(_ bytes: Int64) -> String {
        let safe = max(bytes, 0)
        if safe < 1024 {
            return "\(safe) B"
        }
        let kb = Double(safe) / 1024.0
        if kb < 1024.0 {
            return String(format: "%.1f KB", kb)
        }
        let mb = kb / 1024.0
        if mb < 1024.0 {
            return String(format: "%.1f MB", mb)
        }
        let gb = mb / 1024.0
        return String(format: "%.2f GB", gb)
    }
}
