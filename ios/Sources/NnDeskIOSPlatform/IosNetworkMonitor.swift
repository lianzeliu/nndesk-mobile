// @author kongweiguang

import Dispatch
import Foundation
import NnDeskIOSCore

#if canImport(Network)
import Network
#endif

/// 基于 Apple `Network` 框架 `NWPathMonitor` 的 Wi-Fi ↔ 蜂窝移动网络切换观察器。
/// 捕获真实接口变更后通知共享内核 `notifyNetworkChanged()` 重绑 QUIC 端点并平滑恢复远控流。
public final class IosNetworkPathObserver: NetworkPathObserverProtocol, @unchecked Sendable {
    private let queue = DispatchQueue(label: "com.nndesk.ios.net-path-observer", qos: .utility)
    private let lock = NSLock()
    private var hasReceivedInitialSnapshot: Bool = false
    private var lastSignature: String = ""

    #if canImport(Network)
    private var monitor: NWPathMonitor?
    #endif

    public init() {}

    deinit {
        stopObserving()
    }

    public func startObserving(onPathChanged: @escaping @Sendable () -> Void) {
        stopObserving()

        #if canImport(Network)
        let nextMonitor = NWPathMonitor()
        nextMonitor.pathUpdateHandler = { [weak self] path in
            guard let self else { return }
            let sig = Self.describePathSignature(path)
            var shouldFire = false

            self.lock.lock()
            if !self.hasReceivedInitialSnapshot {
                self.hasReceivedInitialSnapshot = true
                self.lastSignature = sig
            } else if sig != self.lastSignature {
                self.lastSignature = sig
                shouldFire = true
            }
            self.lock.unlock()

            if shouldFire {
                onPathChanged()
            }
        }
        lock.lock()
        self.hasReceivedInitialSnapshot = false
        self.monitor = nextMonitor
        lock.unlock()
        nextMonitor.start(queue: queue)
        #endif
    }

    public func stopObserving() {
        #if canImport(Network)
        lock.lock()
        let active = monitor
        monitor = nil
        hasReceivedInitialSnapshot = false
        lock.unlock()
        active?.cancel()
        #endif
    }

    #if canImport(Network)
    private static func describePathSignature(_ path: NWPath) -> String {
        let statusText: String = switch path.status {
        case .satisfied: "up"
        case .unsatisfied: "down"
        case .requiresConnection: "req"
        @unknown default: "other"
        }
        let interfaces = path.availableInterfaces.map(\.name).joined(separator: ",")
        return "\(statusText):\(interfaces):exp=\(path.isExpensive)"
    }
    #endif
}
