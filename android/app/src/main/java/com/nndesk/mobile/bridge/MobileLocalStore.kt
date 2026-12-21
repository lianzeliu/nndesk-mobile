// @author kongweiguang
package com.nndesk.mobile.bridge

import android.content.Context
import androidx.core.content.edit
import com.nndesk.mobile.theme.NnDeskThemeMode

/**
 * 移动端偏好设置本地零延迟原子持久化存储。
 *
 * 设计原因：在 `Application.onCreate` 首帧渲染前同步恢复用户选择的浅/深主题与操控偏好，
 * 彻底杜绝冷启动先闪白屏再切深色，并与 Rust `TomlSettingsStore` 双向同步中继配置。
 */
class MobileLocalStore(context: Context) {
    private val prefs = context.applicationContext.getSharedPreferences(PREFS_FILE, Context.MODE_PRIVATE)

    /**
     * 读取已持久化的移动端偏好模型。
     */
    fun loadPreferences(): MobilePreferencesUi {
        val themeRaw = prefs.getString(KEY_THEME_MODE, NnDeskThemeMode.SYSTEM.name)
        val themeMode = runCatching { NnDeskThemeMode.valueOf(themeRaw.orEmpty()) }
            .getOrDefault(NnDeskThemeMode.SYSTEM)

        val modeRaw = prefs.getString(KEY_DEFAULT_MODE, SessionInteractionMode.POINTER.name)
        val interactionMode = runCatching { SessionInteractionMode.valueOf(modeRaw.orEmpty()) }
            .getOrDefault(SessionInteractionMode.POINTER)

        // 旧版本地存储的中继策略值已不存在时回退自建服务器中继。
        val relayRaw = prefs.getString(KEY_RELAY_STRATEGY, RelayStrategyUi.CUSTOM_RELAY.name)
        val relayStrategy = runCatching { RelayStrategyUi.valueOf(relayRaw.orEmpty()) }
            .getOrDefault(RelayStrategyUi.CUSTOM_RELAY)

        return MobilePreferencesUi(
            revision = prefs.getLong(KEY_REVISION, 0L),
            themeMode = themeMode,
            reduceMotion = prefs.getBoolean(KEY_REDUCE_MOTION, false),
            defaultInteractionMode = interactionMode,
            defaultLandscape = prefs.getBoolean(KEY_DEFAULT_LANDSCAPE, true),
            defaultAudioEnabled = prefs.getBoolean(KEY_DEFAULT_AUDIO, true),
            autoReadClipboardTicket = prefs.getBoolean(KEY_AUTO_CLIPBOARD, true),
            relayStrategy = relayStrategy,
            customRelayUrl = prefs.getString(KEY_CUSTOM_RELAY_URL, "").orEmpty(),
            serverUrl = prefs.getString(KEY_SERVER_URL, "").orEmpty(),
            accessKey = prefs.getString(KEY_ACCESS_KEY, "").orEmpty(),
        )
    }

    /**
     * 原子写入最新偏好配置并递增修订号。
     */
    fun savePreferences(updated: MobilePreferencesUi): MobilePreferencesUi {
        val nextRev = updated.revision + 1L
        val stored = updated.copy(revision = nextRev)
        prefs.edit {
            putLong(KEY_REVISION, nextRev)
            putString(KEY_THEME_MODE, stored.themeMode.name)
            putBoolean(KEY_REDUCE_MOTION, stored.reduceMotion)
            putString(KEY_DEFAULT_MODE, stored.defaultInteractionMode.name)
            putBoolean(KEY_DEFAULT_LANDSCAPE, stored.defaultLandscape)
            putBoolean(KEY_DEFAULT_AUDIO, stored.defaultAudioEnabled)
            putBoolean(KEY_AUTO_CLIPBOARD, stored.autoReadClipboardTicket)
            putString(KEY_RELAY_STRATEGY, stored.relayStrategy.name)
            putString(KEY_CUSTOM_RELAY_URL, stored.customRelayUrl)
            putString(KEY_SERVER_URL, stored.serverUrl)
            putString(KEY_ACCESS_KEY, stored.accessKey)
        }
        return stored
    }

    companion object {
        private const val PREFS_FILE = "nndesk_mobile_preferences"
        private const val KEY_REVISION = "revision"
        private const val KEY_THEME_MODE = "theme_mode"
        private const val KEY_REDUCE_MOTION = "reduce_motion"
        private const val KEY_DEFAULT_MODE = "default_interaction_mode"
        private const val KEY_DEFAULT_LANDSCAPE = "default_landscape"
        private const val KEY_DEFAULT_AUDIO = "default_audio_enabled"
        private const val KEY_AUTO_CLIPBOARD = "auto_read_clipboard_ticket"
        private const val KEY_RELAY_STRATEGY = "relay_strategy"
        private const val KEY_CUSTOM_RELAY_URL = "custom_relay_url"
        private const val KEY_SERVER_URL = "server_url"
        private const val KEY_ACCESS_KEY = "access_key"
    }
}
