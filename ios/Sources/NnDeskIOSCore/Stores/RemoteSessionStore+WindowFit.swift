// @author kongweiguang

import Foundation

// MARK: - 原物理屏免驱动「单窗就地自适应」、转屏 120ms 防抖重同步与远端字号缩放扩展

extension RemoteSessionStore {
    /// 将有序窗口控制指令串入单通道 FIFO 异步链执行，根除连续快速点击 `A+` -> `100%` 或「单窗自适应」->「还原」在跨 FFI 挂起时发生乱序。
    private func enqueueOrderedWindowControl(_ operation: @escaping @MainActor () async -> Void) async {
        let previous = lastWindowFitControlTask
        let current = Task { @MainActor in
            _ = await previous?.value
            guard !Task.isCancelled else { return }
            await operation()
        }
        lastWindowFitControlTask = current
        await current.value
    }

    /// 开关跨平台免驱动「单窗就地自适应」（`MobileViewportFitRequest`，带被控端特性位门禁与净尺寸记录）。
    public func setMobileWindowFit(
        _ enabled: Bool,
        canvasWidthPt: Int32,
        canvasHeightPt: Int32,
        devicePixelRatioX100: Int32,
        isTablet: Bool
    ) async {
        guard snapshot.capabilities.supportsMobileViewportFit else {
            onToast?("升级远端电脑至新版后可使用单窗就地自适应", .info)
            return
        }
        // 开启须可操控；关闭/还原在观看模式下也放行。
        if enabled {
            guard snapshot.grantedFullControl, snapshot.interactionMode != .viewOnly else {
                onToast?("当前处于观看模式，无法开启单窗就地自适应", .warning)
                return
            }
        }
        if !enabled {
            windowFitResizeDebounceTask?.cancel()
            windowFitResizeDebounceTask = nil
        }
        let clampedW = max(canvasWidthPt, 240)
        let clampedH = max(canvasHeightPt, 180)
        let clampedDpr = max(devicePixelRatioX100, 100)
        let expectedGeneration = connectGeneration
        await enqueueOrderedWindowControl { [weak self] in
            guard let self, self.connectGeneration == expectedGeneration, let client = self.client else { return }
            do {
                try await client.setMobileWindowFit(
                    enabled: enabled,
                    canvasWidthPt: clampedW,
                    canvasHeightPt: clampedH,
                    devicePixelRatioX100: clampedDpr,
                    isTablet: isTablet
                )
                guard self.connectGeneration == expectedGeneration else { return }
                self.lastSyncedWindowFitSizePt = enabled ? (clampedW, clampedH) : nil
                self.applyIncomingSnapshot(client.snapshot())
            } catch {
                guard self.connectGeneration == expectedGeneration else { return }
                self.onToast?(LiveRustTypeMappers.describeError(error), .error)
            }
        }
    }

    /// 监听手机横竖屏旋转、折叠屏展开或 iPad 分屏净宽高变化（排除软键盘遮挡高度）：
    /// 当 `mobileWindowFitEnabled && !mobileWindowFitUserOverridden` 时经 `120ms` 防抖自动重发最新画布长宽比。
    public func scheduleMobileWindowFitViewportResyncIfNeeded(
        unoccludedSize: ViewportSize,
        displayScale: Double,
        isTablet: Bool,
        debounceDuration: Duration = .milliseconds(120)
    ) {
        guard unoccludedSize.width >= 240,
              unoccludedSize.height >= 180,
              snapshot.phase == .streaming,
              snapshot.grantedFullControl,
              snapshot.interactionMode != .viewOnly,
              snapshot.capabilities.supportsMobileViewportFit,
              snapshot.mobileWindowFitEnabled,
              !snapshot.mobileWindowFitUserOverridden
        else {
            windowFitResizeDebounceTask?.cancel()
            windowFitResizeDebounceTask = nil
            return
        }

        let targetW = Int32(unoccludedSize.width.rounded())
        let targetH = Int32(unoccludedSize.height.rounded())
        if let last = lastSyncedWindowFitSizePt,
           abs(last.width - targetW) < 2,
           abs(last.height - targetH) < 2
        {
            return
        }

        let dprX100 = Int32((max(displayScale, 1.0) * 100.0).rounded())
        let expectedGeneration = connectGeneration
        windowFitResizeDebounceTask?.cancel()
        windowFitResizeDebounceTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: debounceDuration)
            guard !Task.isCancelled,
                  let self,
                  self.connectGeneration == expectedGeneration,
                  self.snapshot.phase == .streaming,
                  self.snapshot.grantedFullControl,
                  self.snapshot.interactionMode != .viewOnly,
                  self.snapshot.capabilities.supportsMobileViewportFit,
                  self.snapshot.mobileWindowFitEnabled,
                  !self.snapshot.mobileWindowFitUserOverridden
            else { return }
            await self.setMobileWindowFit(
                true,
                canvasWidthPt: targetW,
                canvasHeightPt: targetH,
                devicePixelRatioX100: dprX100,
                isTablet: isTablet
            )
        }
    }

    /// 调整远端活动窗口字号缩放：`A-` 传 `-1`，`100%` 传 `0`（内核按累计步数自动反向抵消归零），`A+` 传 `+1`。
    public func adjustRemoteFontZoom(delta: Int32) async {
        guard snapshot.capabilities.supportsMobileViewportFit else {
            onToast?("升级远端电脑至新版后可使用远端字号缩放", .info)
            return
        }
        guard snapshot.grantedFullControl, snapshot.interactionMode != .viewOnly else {
            onToast?("当前处于观看模式，无法缩放远端字号", .warning)
            return
        }
        let expectedGeneration = connectGeneration
        await enqueueOrderedWindowControl { [weak self] in
            guard let self, self.connectGeneration == expectedGeneration, let client = self.client else { return }
            do {
                try await client.adjustRemoteFontZoom(delta: delta)
                guard self.connectGeneration == expectedGeneration else { return }
                self.applyIncomingSnapshot(client.snapshot())
            } catch {
                guard self.connectGeneration == expectedGeneration else { return }
                self.onToast?(LiveRustTypeMappers.describeError(error), .error)
            }
        }
    }

    /// 一键强制还原被控端全部由单窗自适应调整过的窗口矩形与字号步数。
    public func restoreAllRemoteWindows() async {
        guard snapshot.capabilities.supportsMobileViewportFit else { return }
        windowFitResizeDebounceTask?.cancel()
        windowFitResizeDebounceTask = nil
        let expectedGeneration = connectGeneration
        await enqueueOrderedWindowControl { [weak self] in
            guard let self, self.connectGeneration == expectedGeneration, let client = self.client else { return }
            do {
                try await client.restoreAllRemoteWindows()
                guard self.connectGeneration == expectedGeneration else { return }
                self.lastSyncedWindowFitSizePt = nil
                self.applyIncomingSnapshot(client.snapshot())
                self.onToast?("已请求还原远端全部窗口尺寸与字号", .info)
            } catch {
                guard self.connectGeneration == expectedGeneration else { return }
                self.onToast?(LiveRustTypeMappers.describeError(error), .error)
            }
        }
    }

}
