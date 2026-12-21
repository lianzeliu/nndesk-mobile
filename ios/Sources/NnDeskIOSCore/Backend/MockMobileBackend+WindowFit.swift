// @author kongweiguang

import Foundation

// MARK: - Mock 单窗就地自适应与字号缩放扩展

extension MockRemoteSessionClient {
    public func setMobileWindowFit(
        enabled: Bool,
        canvasWidthPt: Int32,
        canvasHeightPt: Int32,
        devicePixelRatioX100: Int32,
        isTablet: Bool
    ) async throws {
        let snap = lock.withLock {
            lastWindowFitParams = (enabled, canvasWidthPt, canvasHeightPt, devicePixelRatioX100, isTablet)
            windowFitCallHistory.append((enabled, canvasWidthPt, canvasHeightPt))
            currentSnapshot.mobileWindowFitEnabled = enabled
            currentSnapshot.mobileWindowFitActive = enabled
            currentSnapshot.mobileWindowFitUserOverridden = false
            return currentSnapshot
        }
        callbacks.onSnapshotChanged(snap)
    }

    /// 供测试模拟被控端宿主机有人手动拖动窗口触发 `user_overridden = true` 让权。
    public func simulateHostWindowFitUserOverridden() {
        let snap = lock.withLock {
            currentSnapshot.mobileWindowFitUserOverridden = true
            return currentSnapshot
        }
        callbacks.onSnapshotChanged(snap)
    }

    /// 供测试模拟连接至旧版（`<= v0.1.10`，不支持单窗就地自适应）被控端。
    public func simulateLegacyHostWithoutViewportFit() {
        let snap = lock.withLock {
            currentSnapshot.capabilities.supportsMobileViewportFit = false
            return currentSnapshot
        }
        callbacks.onSnapshotChanged(snap)
    }

    public func adjustRemoteFontZoom(delta: Int32) async throws {
        let delayMs = lock.withLock { fontZoomDelayMs }
        if delayMs > 0 && delta != 0 {
            try? await Task.sleep(for: .milliseconds(delayMs))
        }
        let snap = lock.withLock {
            sentFontZoomDeltas.append(delta)
            if delta == 0 {
                currentSnapshot.remoteFontZoomSteps = 0
            } else {
                currentSnapshot.remoteFontZoomSteps = min(max(currentSnapshot.remoteFontZoomSteps + delta, -8), 8)
            }
            return currentSnapshot
        }
        callbacks.onSnapshotChanged(snap)
    }

    public func restoreAllRemoteWindows() async throws {
        let snap = lock.withLock {
            restoreAllWindowsCallCount += 1
            currentSnapshot.mobileWindowFitEnabled = false
            currentSnapshot.mobileWindowFitActive = false
            currentSnapshot.mobileWindowFitUserOverridden = false
            currentSnapshot.remoteFontZoomSteps = 0
            return currentSnapshot
        }
        callbacks.onSnapshotChanged(snap)
    }

}

