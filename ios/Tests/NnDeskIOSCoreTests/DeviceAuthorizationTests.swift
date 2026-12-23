// @author kongweiguang
import XCTest
import NnDeskMobileCore
@testable import NnDeskIOSCore

final class DeviceAuthorizationTests: XCTestCase {
    /// 发现心跳过期时，当前设备的会话仍允许远端工具使用同一可达门禁。
    func testActiveSessionOverridesOfflineDiscovery() {
        let peer = device("desk", "abc")
        XCTAssertFalse(peer.reachable(activeSession: false))
        XCTAssertTrue(peer.reachable(activeSession: true))
    }

    /// 延迟失败和网络错误保留新密码，明确拒绝后下次请求回到输入框。
    func testOnlyMatchingAuthFailuresInvalidateCredentials() {
        var cache = DeviceAuthorization()
        let peer = device("desk", "abc")
        let other = device("other", "abc")
        cache.remember("new", for: peer)
        cache.remember("new", for: other)
        cache.reject(MobileError.Network(reason: "timeout"), submitted: "new", for: peer)
        cache.reject(MobileError.AuthFailed(reason: "denied"), submitted: "old", for: peer)
        XCTAssertEqual(cache.credential(for: peer, activeSession: false), "new")
        cache.reject(DeviceHandshakeFailure(reason: "验证码已过期"), submitted: "new", for: peer)
        XCTAssertNil(cache.credential(for: peer, activeSession: false))
        XCTAssertEqual(cache.credential(for: other, activeSession: false), "new")
        XCTAssertTrue(DeviceAuthorization.isAuthenticationFailure(MobileError.AuthFailed(reason: "denied")))
    }

    /// 别名、替换端点及另一设备不应继承凭据，同一端点的大小写差异除外。
    func testCredentialScopeAndRevocation() {
        var cache = DeviceAuthorization()
        let first = device("desk", "abc")
        XCTAssertNil(cache.credential(for: first, activeSession: false))
        cache.remember("  p-in word  ", for: first)
        XCTAssertEqual(cache.credential(for: device("desk", "ABC"), activeSession: false), "p-in word")
        XCTAssertNil(cache.credential(for: device("other", "abc"), activeSession: false))
        XCTAssertNil(cache.credential(for: device("desk", "def"), activeSession: false))
        cache.remember(" \n", for: first)
        XCTAssertNil(cache.credential(for: first, activeSession: false))
    }

    /// 与 Android 一致，匹配会话或同账号授权均不传送缓存中的密码。
    func testTrustedAndActiveSessionsBypassThePrompt() {
        var cache = DeviceAuthorization()
        var peer = device("desk", "abc")
        cache.remember("secret", for: peer)
        XCTAssertEqual(cache.credential(for: peer, activeSession: true), "")
        peer.sameAccountTrusted = true
        XCTAssertEqual(cache.credential(for: peer, activeSession: false), "")
    }

    /// 替换端点时释放旧身份凭据。
    @MainActor
    func testReplacingEndpointClearsCredential() {
        let store = ConsoleStore(backend: nil)
        let previous = device("desk", "abc")
        store.devices = [previous]
        store.deviceAuthorization.remember("old", for: previous)
        store.devices = [device("desk", "def")]
        XCTAssertNil(store.deviceAuthorization.credential(for: previous, activeSession: false))
    }

    /// 别名接管：旧卡消失、同自定义 ID 新卡出现时密码迁移；无接替者回收。
    @MainActor
    func testCredentialMigratesToSameAliasReplacement() {
        let store = ConsoleStore(backend: nil)
        let previous = device("desk", "abc", alias: "666")
        store.devices = [previous]
        store.deviceAuthorization.remember("secret", for: previous)
        let replacement = device("new-desk", "def", alias: "666")
        store.devices = [replacement]
        XCTAssertEqual(store.deviceAuthorization.credential(for: replacement, activeSession: false), "secret")
        XCTAssertNil(store.deviceAuthorization.credential(for: previous, activeSession: false))
        store.devices = [device("x", "y", alias: "777")]
        XCTAssertNil(store.deviceAuthorization.credential(for: replacement, activeSession: false))
    }

    /// 固定非身份字段，让测试只比较设备记录与端点。
    private func device(_ id: String, _ endpoint: String, alias: String? = nil) -> DeviceItem {
        DeviceItem(deviceId: id, name: "Desk", customAlias: alias, endpointId: endpoint, shortEndpointId: endpoint)
    }
}
