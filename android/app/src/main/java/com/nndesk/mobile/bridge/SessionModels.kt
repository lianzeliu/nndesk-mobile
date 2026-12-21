// @author kongweiguang
package com.nndesk.mobile.bridge

import androidx.compose.runtime.Immutable

/**
 * 远端主机操作系统分类，用于原创几何图标渲染与平台快捷键提示。
 */
enum class DeviceOsKind {
    WINDOWS,
    MACOS,
    LINUX,
    UNKNOWN,
}

/**
 * 设备实时可达状态，严禁伪造在线态。
 */
enum class DeviceReachability {
    ONLINE,
    OFFLINE,
    BUSY,
}

/**
 * 传输路径分类，驱动会话 HUD 与状态微胶囊真实展示。
 */
enum class TransportPathUi {
    CONNECTING,
    DIRECT_LAN,
    DIRECT_WAN,
    RELAY,
}

/**
 * 远程桌面会话显式阶段，对齐领域层 `SessionPhase`。
 */
enum class SessionLifecyclePhase {
    IDLE,
    RESOLVING_PEER,
    CONNECTING_TRANSPORT,
    AUTHENTICATING,
    NEGOTIATING_STREAM,
    STREAMING,
    RECONNECTING,
    DISCONNECTING,
    CLOSED,
    FAILED,
}

/**
 * 移动端触控交互四态模式（鼠标指针 / 触屏直点 / 单指滚屏 / 观看防误触模式），与 Rust `MobileInteractionMode` 1:1 透传。
 */
enum class SessionInteractionMode {
    POINTER,
    TOUCH,
    SCROLL,
    VIEW_ONLY,
}

/**
 * 移动端画质档位预设（自动 / 原画 / 超清 / 流畅）。
 */
enum class StreamQualityTier {
    AUTO,
    ULTRA,
    HD,
    SMOOTH,
}

/**
 * 鼠标物理按键枚举。
 */
enum class RemoteMouseButton {
    LEFT,
    RIGHT,
    MIDDLE,
    BACK,
    FORWARD,
}

/**
 * 远端系统电源与安全组合键指令。
 */
enum class RemotePowerCommand {
    LOCK_SCREEN,
    SIGN_OUT,
    RESTART,
    SHUTDOWN,
    SEND_CTRL_ALT_DEL,
}

/**
 * 远端物理或虚拟显示器拓扑描述。
 */
@Immutable
data class RemoteDisplayInfo(
    val id: Int,
    val name: String,
    val modelName: String? = null,
    val width: Int = 1920,
    val height: Int = 1080,
    val refreshHz: Int = 60,
    val isPrimary: Boolean = false,
    val isVirtual: Boolean = false,
    val dpiScalePercent: Int = 100,
) {
    /**
     * 生成紧凑易读的屏幕标签（附带真实型号或虚拟屏标识）。
     */
    fun displayTitle(): String =
        when {
            isVirtual -> "$name (虚拟屏)"
            !modelName.isNullOrBlank() -> "$name ($modelName)"
            else -> name
        }
}

/**
 * 远端光标形状位图与本地 0ms 归一化光标位置快照。
 */
@Immutable
data class RemoteCursorState(
    val shapeId: Long = 0L,
    val visible: Boolean = true,
    val width: Int = 0,
    val height: Int = 0,
    val hotspotX: Int = 0,
    val hotspotY: Int = 0,
    val rgbaBytes: ByteArray = ByteArray(0),
    val xUnit: Float = 0.5f,
    val yUnit: Float = 0.5f,
) {
    override fun equals(other: Any?): Boolean {
        if (this === other) return true
        if (other !is RemoteCursorState) return false
        return shapeId == other.shapeId &&
            visible == other.visible &&
            width == other.width &&
            height == other.height &&
            hotspotX == other.hotspotX &&
            hotspotY == other.hotspotY &&
            xUnit == other.xUnit &&
            yUnit == other.yUnit &&
            rgbaBytes.contentEquals(other.rgbaBytes)
    }

    override fun hashCode(): Int {
        var result = shapeId.hashCode()
        result = 31 * result + visible.hashCode()
        result = 31 * result + width
        result = 31 * result + height
        result = 31 * result + hotspotX
        result = 31 * result + hotspotY
        result = 31 * result + rgbaBytes.contentHashCode()
        result = 31 * result + xUnit.hashCode()
        result = 31 * result + yUnit.hashCode()
        return result
    }
}

/**
 * 会话实时网络与编解码遥测快照。
 */
@Immutable
data class SessionTelemetryUi(
    val path: TransportPathUi = TransportPathUi.CONNECTING,
    val rttMs: Int = 0,
    val fps: Float = 0f,
    val bitrateKbps: Int = 0,
    val frameDelayMs: Float = 0f,
    val packetLossPct: Float = 0f,
    val width: Int = 1920,
    val height: Int = 1080,
    val codecLabel: String = "HEVC",
    val hwAccelerated: Boolean = true,
    val jitterMs: Int = 0,
    val txBitrateKbps: Int = 0,
    val hostHwEncode: Boolean? = null,
    val captureBackend: String? = null,
) {
    /**
     * 返回用于悬浮球微胶囊与 HUD 的路径短标签。
     */
    fun pathBadgeText(): String =
        when (path) {
            TransportPathUi.CONNECTING -> "连接中"
            TransportPathUi.DIRECT_LAN -> "LAN P2P"
            TransportPathUi.DIRECT_WAN -> "UDP P2P"
            TransportPathUi.RELAY -> "RELAY"
        }
}

/**
 * 被控端平台支持能力声明，指导控制中心置灰提示与权限引导。
 */
@Immutable
data class HostCapabilityUi(
    val supportsVirtualDisplay: Boolean = true,
    val supportsPrivacyScreen: Boolean = true,
    val supportsHostMute: Boolean = true,
    val supportsCtrlAltDel: Boolean = true,
    val supportsMicPassthrough: Boolean = true,
    val supportsDpiScale: Boolean = true,
    /** 被控端是否宣告 `FEAT_MOBILE_VIEWPORT_FIT`（旧版 `<= v0.1.10` 主机为 `false`）。 */
    val supportsMobileViewportFit: Boolean = false,
    val missingPermissions: List<String> = emptyList(),
)

/**
 * 远程桌面会话完整响应式视图状态。
 */
@Immutable
data class RemoteSessionUiState(
    val sessionId: String = "preview-session",
    val deviceId: String? = null,
    val endpointId: String = "",
    val peerName: String = "远端主机",
    val peerOs: DeviceOsKind = DeviceOsKind.WINDOWS,
    val phase: SessionLifecyclePhase = SessionLifecyclePhase.CONNECTING_TRANSPORT,
    val reconnectAttempt: Int = 0,
    val connectedElapsedSecs: Long = 0L,
    /** 被控端握手是否授予完整操控权限；`false` 表示远端强制只读观看，不可切离 `VIEW_ONLY`。 */
    val grantedFullControl: Boolean = true,
    val interactionMode: SessionInteractionMode = SessionInteractionMode.POINTER,
    val qualityTier: StreamQualityTier = StreamQualityTier.AUTO,
    val targetFps: Int = 60,
    val forceRelay: Boolean = false,
    val displays: List<RemoteDisplayInfo> = listOf(
        RemoteDisplayInfo(id = 0, name = "显示屏 1", width = 1920, height = 1080, isPrimary = true),
    ),
    val activeDisplayId: Int = 0,
    val phoneAspectVirtualDisplayEnabled: Boolean = false,
    val videoWidth: Int = 1920,
    val videoHeight: Int = 1080,
    val localAudioMuted: Boolean = false,
    val micPassthroughEnabled: Boolean = false,
    val hostAudioMuted: Boolean = false,
    val privacyScreenEnabled: Boolean = false,
    val lockOnDisconnectEnabled: Boolean = false,
    val landscapeLocked: Boolean = true,
    val telemetry: SessionTelemetryUi = SessionTelemetryUi(),
    val cursor: RemoteCursorState = RemoteCursorState(),
    val capabilities: HostCapabilityUi = HostCapabilityUi(),
    val bannerMessage: String? = null,
    val errorMessage: String? = null,
    /** 被控端键鼠注入遭遇 Windows UIPI / 高权限窗口拦截（需提权服务接管）。 */
    val inputElevationRequired: Boolean = false,
    /** 已发起 `requestInputElevation()`，正在等待被控端服务接管（30s 超时保护）。 */
    val inputElevationPending: Boolean = false,
    /** 原物理屏免驱动「单窗就地自适应」用户开关态。 */
    val mobileWindowFitEnabled: Boolean = false,
    /** 被控端当前是否正对活动窗口生效几何适配。 */
    val mobileWindowFitActive: Boolean = false,
    /** 宿主机侧有人手动拖窗后自动让出控制权标记。 */
    val mobileWindowFitUserOverridden: Boolean = false,
    /** 被控端回传的单窗自适应说明（如 macOS 辅助功能未授权提示）。 */
    val mobileWindowFitDetail: String? = null,
    /** 累计注入的远端字号缩放步数（`0` 表示 `100%`）。 */
    val remoteFontZoomSteps: Int = 0,
    /** 会话实时白话链路诊断结果。 */
    val linkDiagnosis: LinkDiagnosisUi? = null,
    /** 是否正在执行会话链路诊断。 */
    val linkDiagnosing: Boolean = false,
) {
    /**
     * 当前会话是否允许向远端发起操控或变更。
     *
     * 设计原因：必须同时满足「被控端已授予完整操控权限」且「本地未锁定为观看防误触模式」，
     * 防止只读授权或本地观看模式下触发窗口自适应、分辨率变更、剪贴板推送或键鼠输入。
     */
    val canMutateRemote: Boolean
        get() = grantedFullControl && interactionMode != SessionInteractionMode.VIEW_ONLY
}

/**
 * USB HID Usage Page 0x07 常用键码与修饰键掩码常量，对齐 `nndesk_protocol::hid::usage`。
 */
object HidKeyCodes {
    const val MOD_SHIFT: Int = 1 shl 0
    const val MOD_CTRL: Int = 1 shl 1
    const val MOD_ALT: Int = 1 shl 2
    const val MOD_META: Int = 1 shl 3

    const val A: Int = 0x04
    const val C: Int = 0x06
    const val D: Int = 0x07
    const val L: Int = 0x0F
    const val V: Int = 0x19
    const val X: Int = 0x1B
    const val Y: Int = 0x1C
    const val Z: Int = 0x1D
    const val DIGIT_1: Int = 0x1E
    const val DIGIT_0: Int = 0x27

    const val ENTER: Int = 0x28
    const val ESCAPE: Int = 0x29
    const val BACKSPACE: Int = 0x2A
    const val TAB: Int = 0x2B
    const val SPACE: Int = 0x2C

    const val F1: Int = 0x3A
    const val F2: Int = 0x3B
    const val F3: Int = 0x3C
    const val F4: Int = 0x3D
    const val F5: Int = 0x3E
    const val F6: Int = 0x3F
    const val F7: Int = 0x40
    const val F8: Int = 0x41
    const val F9: Int = 0x42
    const val F10: Int = 0x43
    const val F11: Int = 0x44
    const val F12: Int = 0x45

    const val INSERT: Int = 0x49
    const val HOME: Int = 0x4A
    const val PAGE_UP: Int = 0x4B
    const val DELETE: Int = 0x4C
    const val END: Int = 0x4D
    const val PAGE_DOWN: Int = 0x4E
    const val ARROW_RIGHT: Int = 0x4F
    const val ARROW_LEFT: Int = 0x50
    const val ARROW_DOWN: Int = 0x51
    const val ARROW_UP: Int = 0x52

    const val CONTROL_LEFT: Int = 0xE0
    const val SHIFT_LEFT: Int = 0xE1
    const val ALT_LEFT: Int = 0xE2
    const val META_LEFT: Int = 0xE3

    /**
     * 将可打印 ASCII 字符映射为 `(hidUsage, needsShift)`；非标准 ASCII 字符返回 `null` 以便走 Unicode 文本通道。
     */
    fun asciiCharToHid(ch: Char): Pair<Int, Boolean>? =
        when (ch) {
            in 'a'..'z' -> (A + (ch - 'a')) to false
            in 'A'..'Z' -> (A + (ch - 'A')) to true
            in '1'..'9' -> (DIGIT_1 + (ch - '1')) to false
            '0' -> DIGIT_0 to false
            '\n', '\r' -> ENTER to false
            '\t' -> TAB to false
            ' ' -> SPACE to false
            '-' -> 0x2D to false
            '_' -> 0x2D to true
            '=' -> 0x2E to false
            '+' -> 0x2E to true
            '[' -> 0x2F to false
            '{' -> 0x2F to true
            ']' -> 0x30 to false
            '}' -> 0x30 to true
            '\\' -> 0x31 to false
            '|' -> 0x31 to true
            ';' -> 0x33 to false
            ':' -> 0x33 to true
            '\'' -> 0x34 to false
            '"' -> 0x34 to true
            '`' -> 0x35 to false
            '~' -> 0x35 to true
            ',' -> 0x36 to false
            '<' -> 0x36 to true
            '.' -> 0x37 to false
            '>' -> 0x37 to true
            '/' -> 0x38 to false
            '?' -> 0x38 to true
            '!' -> DIGIT_1 to true
            '@' -> (DIGIT_1 + 1) to true
            '#' -> (DIGIT_1 + 2) to true
            '$' -> (DIGIT_1 + 3) to true
            '%' -> (DIGIT_1 + 4) to true
            '^' -> (DIGIT_1 + 5) to true
            '&' -> (DIGIT_1 + 6) to true
            '*' -> (DIGIT_1 + 7) to true
            '(' -> (DIGIT_1 + 8) to true
            ')' -> DIGIT_0 to true
            else -> null
        }
}

/** 已结束的握手仍可显示错误和重试，但不能为工具提供活跃会话归属。 */
internal val RemoteSessionUiState.hasLiveOwnership: Boolean
    get() = when (phase) {
        SessionLifecyclePhase.IDLE, SessionLifecyclePhase.FAILED, SessionLifecyclePhase.CLOSED,
        SessionLifecyclePhase.DISCONNECTING -> false
        else -> true
    }
