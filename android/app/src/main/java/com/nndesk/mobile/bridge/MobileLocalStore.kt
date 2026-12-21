// @author kongweiguang
package com.nndesk.mobile.bridge

import android.content.Context
import androidx.core.content.edit
import com.nndesk.mobile.theme.NnDeskThemeMode
import org.json.JSONArray
import org.json.JSONObject

/**
 * 移动端偏好设置本地零延迟原子持久化存储。
 *
 * 设计原因：在 `Application.onCreate` 首帧渲染前同步恢复用户选择的浅/深主题与操控偏好，
 * 彻底杜绝冷启动先闪白屏再切深色，并与 Rust `TomlSettingsStore` 双向同步中继配置；
 * 同时持久化每台受控电脑的用户自定义「快速启动」程序列表。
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

    /**
     * 读取本地持久化的全部设备自定义快速启动应用映射（`endpointId.lowercase() -> List<RemoteAppItemUi>`）。
     */
    fun loadAllCustomApps(): Map<String, List<RemoteAppItemUi>> {
        val raw = prefs.getString(KEY_CUSTOM_APPS_JSON, null) ?: return emptyMap()
        return runCatching {
            val root = JSONObject(raw)
            val result = linkedMapOf<String, List<RemoteAppItemUi>>()
            val keys = root.keys()
            while (keys.hasNext()) {
                val ep = keys.next()
                val arr = root.optJSONArray(ep) ?: continue
                val items = buildList {
                    for (i in 0 until arr.length()) {
                        val obj = arr.optJSONObject(i) ?: continue
                        val name = obj.optString("name").trim()
                        val path = obj.optString("path").trim()
                        if (name.isEmpty() || path.isEmpty()) continue
                        val argsArr = obj.optJSONArray("args")
                        val args = buildList {
                            if (argsArr != null) {
                                for (j in 0 until argsArr.length()) {
                                    val arg = argsArr.optString(j).trim()
                                    if (arg.isNotEmpty()) add(arg)
                                }
                            }
                        }
                        add(
                            RemoteAppItemUi(
                                name = name,
                                executablePath = path,
                                iconKey = obj.optString("iconKey").trim().ifEmpty { null },
                                args = args,
                                isCustom = true,
                            ),
                        )
                    }
                }
                if (items.isNotEmpty()) {
                    result[ep.lowercase()] = items
                }
            }
            result
        }.getOrDefault(emptyMap())
    }

    /**
     * 原子覆盖保存某台设备名下的自定义快速启动列表。
     */
    fun saveCustomAppsForEndpoint(endpointId: String, apps: List<RemoteAppItemUi>): Map<String, List<RemoteAppItemUi>> {
        val normalizedKey = endpointId.trim().lowercase()
        if (normalizedKey.isEmpty()) return loadAllCustomApps()
        val updated = LinkedHashMap(loadAllCustomApps())
        if (apps.isEmpty()) {
            updated.remove(normalizedKey)
        } else {
            updated[normalizedKey] = apps.map { it.copy(isCustom = true) }
        }
        val root = JSONObject()
        for ((ep, list) in updated) {
            val arr = JSONArray()
            for (item in list) {
                val obj = JSONObject()
                    .put("name", item.name)
                    .put("path", item.executablePath)
                if (!item.iconKey.isNullOrBlank()) obj.put("iconKey", item.iconKey)
                if (item.args.isNotEmpty()) {
                    val argsArr = JSONArray()
                    item.args.forEach(argsArr::put)
                    obj.put("args", argsArr)
                }
                arr.put(obj)
            }
            root.put(ep, arr)
        }
        prefs.edit {
            putString(KEY_CUSTOM_APPS_JSON, root.toString())
        }
        return updated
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
        private const val KEY_CUSTOM_APPS_JSON = "custom_remote_apps_v1"
    }
}
