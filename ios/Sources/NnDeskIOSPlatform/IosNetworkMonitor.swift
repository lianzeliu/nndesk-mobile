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
        let interfaces = path.availableInterfaces
            .map { "\($0.name)/\($0.type)" }
            .joined(separator: ",")
        // 换 Wi-Fi 前后接口名同为 en0、状态同为 satisfied，只看接口名会判定
        // 「没变化」而不重绑，旧 UDP 套接字绑在旧地址上连不上同内网机器。
        // 签名必须带网关与本机地址，地址一变就触发核心重绑。
        let gateways = path.gateways.map { "\($0)" }.joined(separator: ",")
        return "\(statusText):\(interfaces):gw=\(gateways):addrs=\(localAddressSignature()):exp=\(path.isExpensive)"
    }

    /// 枚举本机非回环接口地址（IPv4/IPv6）拼签名，DHCP 换址即可被发现。
    private static func localAddressSignature() -> String {
        var head: UnsafeMutablePointer<ifaddrs>?
        guard getifaddrs(&head) == 0, let first = head else { return "" }
        defer { freeifaddrs(head) }
        var parts: [String] = []
        var cursor: UnsafeMutablePointer<ifaddrs>? = first
        while let entry = cursor {
            defer { cursor = entry.pointee.ifa_next }
            guard let addr = entry.pointee.ifa_addr else { continue }
            let family = addr.pointee.sa_family
            guard family == sa_family_t(AF_INET) || family == sa_family_t(AF_INET6) else { continue }
            let flags = Int32(entry.pointee.ifa_flags)
            guard flags & IFF_UP != 0, flags & IFF_LOOPBACK == 0 else { continue }
            var host = [CChar](repeating: 0, count: Int(NI_MAXHOST))
            let len = socklen_t(family == sa_family_t(AF_INET)
                ? MemoryLayout<sockaddr_in>.size
                : MemoryLayout<sockaddr_in6>.size)
            guard getnameinfo(addr, len, &host, socklen_t(host.count), nil, 0, NI_NUMERICHOST) == 0
            else { continue }
            let name = String(cString: entry.pointee.ifa_name)
            parts.append("\(name)=\(String(cString: host))")
        }
        return parts.sorted().joined(separator: ",")
    }
    #endif
}
