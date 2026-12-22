// @author kongweiguang

import Foundation

// MARK: - RemoteSessionStore 前后台三态生命周期、最小化恢复与系统服务回执扩展

extension RemoteSessionStore {
    /// 统一处理三态生命周期相位：
    /// - `.inactive`（下拉系统通知栏/控制中心或 iPad 分屏失焦）：画面仍可见，**保持视频硬解与音频不断流**，仅立即释放物理键/修饰键与刹停惯性防卡键；
    /// - `.background`（真正退入后台/锁屏）：同步 `detachVideoSink()`、挂起视频缓冲并暂停 `CoreAudioSessionEngine`；
    /// - `.active`（返回前台激活）：按需平滑恢复音频与视频渲染器并请求即时 IDR。
    public func handleScenePhase(_ phase: AppScenePhase) {
        switch phase {
        case .active:
            handleDidBecomeActive()
        case .inactive:
            handleSceneInactive()
        case .background:
            handleDidEnterBackground()
        }
    }

    /// 进入 `.inactive` 瞬态失焦（画面仍可见）：仅立即刹停惯性并释放全部修饰键、物理键与鼠标锁，不解绑视频流与音频。
    public func handleSceneInactive() {
        releaseAllModifiersAndLocks()
    }

    /// 兼容旧名：对应 UIKit `willResignActive`（`.inactive`），保持画面不断流并立即释放修饰键。
    public func handleWillResignActive() {
        handleSceneInactive()
    }

    /// 真正进入 `.background` 后台或锁屏：同步释放修饰键、解绑视频硬解（防 `-12903`）并暂停 `CoreAudioSessionEngine`。
    public func handleDidEnterBackground() {
        releaseAllModifiersAndLocks()
        guard client != nil || snapshot.phase.isActiveOrConnecting else { return }
        isSuspendedForBackground = true
        client?.detachVideoSink()
        videoRenderer.suspendForBackground()
        audioEngine.suspendForBackground()
    }

    /// 回到 `.active` 前台激活态：
    /// - 若从 `.background` 返回，平滑恢复 `CoreAudioSessionEngine`，并在未最小化时重置失效渲染器、重绑 `videoSink` 并请求 IDR；
    /// - 若仅从 `.inactive` 返回且渲染器健康不断流，零丢帧无感续播（若渲染层在 `.inactive` 期间意外失效亦自动自愈并补请求 IDR）。
    public func handleDidBecomeActive() {
        guard let client, snapshot.phase.isActiveOrConnecting else {
            isSuspendedForBackground = false
            return
        }
        let wasBackgrounded = isSuspendedForBackground
        isSuspendedForBackground = false
        if wasBackgrounded {
            audioEngine.resumeFromBackground()
        }
        guard !isMinimized else { return }
        let needsExplicitIdr = videoRenderer.prepareForForegroundResume()
        if wasBackgrounded {
            client.attachVideoSink()
        }
        if wasBackgrounded || needsExplicitIdr {
            Task { try? await client.requestIdr() }
        }
    }

    /// 最小化远控会话退回主控台：收起软键盘、释放修饰键并解绑视频渲染器，避免后台持续解码。
    public func suspendVideoForMinimize() {
        isMinimized = true
        releaseAllModifiersAndLocks()
        setKeyboardMode(.hidden)
        activeDrawer = .none
        client?.detachVideoSink()
        videoRenderer.suspendForBackground()
    }

    /// 从主控台重返活跃远控会话：重新绑定 `videoSink` 并主动请求 IDR 关键帧，杜绝重返黑屏。
    public func resumeVideoAfterMinimize() {
        isMinimized = false
        guard let client, snapshot.phase.isActiveOrConnecting, !isSuspendedForBackground else { return }
        _ = videoRenderer.prepareForForegroundResume()
        client.attachVideoSink()
        Task { try? await client.requestIdr() }
    }

    /// 消费远端 `SystemControlAck`：区分高权限服务接管（`HostServiceTakeover`）、被动 UIPI 阻断通知（`InputElevationRequired`）与常规系统回执。
    func handleSystemControlAck(action: String, accepted: Bool, detail: String?) {
        let trimmed = detail?.trimmingCharacters(in: .whitespacesAndNewlines)
        let nonEmptyDetail = (trimmed?.isEmpty == false) ? trimmed : nil

        switch action {
        case "HostServiceTakeover":
            cancelInputElevationTimeout()
            inputElevationInFlight = false
            if accepted {
                inputElevationRequired = false
                serviceTakeoverReconnecting = true
                onToast?(nonEmptyDetail ?? "被控端高权限系统服务已就绪，正在自动切换并重连…", .info)
            } else {
                onToast?(nonEmptyDetail ?? "被控端服务接管失败，请稍后手动重连", .warning)
            }

        case "InputElevationRequired":
            if accepted {
                inputElevationRequired = false
                if let text = nonEmptyDetail, text.contains("自动切换至服务托管") {
                    cancelInputElevationTimeout()
                    inputElevationInFlight = false
                    serviceTakeoverReconnecting = true
                    onToast?(text, .info)
                }
            } else {
                let isPassiveProbe = nonEmptyDetail.map { !$0.contains("系统服务") && !$0.contains("观看模式") } ?? true
                if isPassiveProbe {
                    inputElevationRequired = true
                } else {
                    cancelInputElevationTimeout()
                    inputElevationInFlight = false
                    onToast?(nonEmptyDetail ?? "未能启用高权限控制", .warning)
                }
            }

        case "EnableHostService":
            cancelInputElevationTimeout()
            inputElevationInFlight = false
            if accepted {
                inputElevationRequired = false
                onToast?(nonEmptyDetail ?? "被控端已启用系统服务高权限控制", .success)
            } else {
                onToast?(nonEmptyDetail ?? "未能启用高权限控制，请在被控端手动开启后台系统服务", .warning)
            }

        case "MobileViewportFit":
            if let nonEmptyDetail {
                onToast?(nonEmptyDetail, accepted ? .info : .warning)
            } else if !accepted {
                onToast?("单窗就地自适应未生效，被控端未给出原因", .warning)
            }

        default:
            // 含 Ctrl+Alt+Del 等系统指令：拒绝且无 detail 时也不能静默。
            if !accepted {
                onToast?(nonEmptyDetail ?? "远端操作失败，被控端未给出原因", .warning)
            }
        }
    }
}
