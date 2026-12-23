// @author kongweiguang
package com.nndesk.mobile.bridge

import com.nndesk.mobile.core.MobileException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

/** 控制器与界面共享内存缓存，让导航离开详情页后的认证错误仍能撤销凭据。 */
class DeviceCredentialCache {
    private val entries = MutableStateFlow<Map<Pair<String, String>, String>>(emptyMap())
    val credentials = entries.asStateFlow()

    /** 每条凭据对应的自定义 ID（别名接管迁移用，不参与索引）。 */
    private val aliases = mutableMapOf<Pair<String, String>, String>()

    /** 空输入保留菜单主动清除语义，设备标识与端点始终共同参与索引。 */
    fun remember(device: DeviceCardUi, credential: String) {
        val key = device.deviceId to device.endpointId.trim().lowercase()
        val value = credential.trim()
        val alias = device.customAlias?.trim()?.lowercase()?.takeIf { it.isNotEmpty() }
        synchronized(aliases) {
            if (value.isEmpty() || alias == null) aliases.remove(key) else aliases[key] = alias
        }
        entries.update { if (value.isEmpty()) it - key else it + (key to value) }
    }

    /**
     * 设备簿决定有效键。旧记录消失但同自定义 ID 的新主机出现（删配置重生成接管）时，
     * 已保存密码迁移到新卡；无同别名接替者才回收旧条目。
     */
    fun retain(devices: List<DeviceCardUi>) {
        val valid = devices.mapTo(HashSet()) { it.deviceId to it.endpointId.trim().lowercase() }
        val byAlias = devices.mapNotNull { dev ->
            dev.customAlias?.trim()?.lowercase()?.takeIf { it.isNotEmpty() }
                ?.let { it to (dev.deviceId to dev.endpointId.trim().lowercase()) }
        }.toMap()
        // 不用 entries.update：其 lambda 可能重试，别名迁移副作用不能重放。
        synchronized(aliases) {
            val map = entries.value
            val next = map.filterKeys(valid::contains).toMutableMap()
            for ((key, value) in map) {
                if (key in valid) continue
                val alias = aliases[key]
                val target = alias?.let { byAlias[it] }
                if (target != null && target !in next) {
                    next[target] = value
                    aliases[target] = alias
                }
                aliases.remove(key)
            }
            entries.value = next
        }
    }

    /** 只移除本次实际提交的凭据，迟到的旧错误不会覆盖用户刚输入的新密码。 */
    fun rejected(deviceId: String?, endpoint: String, submitted: String, error: Throwable) {
        if (deviceId == null || submitted.isBlank() || !isDeviceAuthenticationError(error)) return
        val key = deviceId to endpoint.trim().lowercase()
        entries.update {
            if (it[key] == submitted.trim()) {
                synchronized(aliases) { aliases.remove(key) }
                it - key
            } else it
        }
    }
}

/** 首选 UniFFI 分类；握手监听器只提供文本，因此只识别明确的认证拒绝。 */
internal fun isDeviceAuthenticationError(error: Throwable): Boolean =
    generateSequence(error) { it.cause }.any { problem ->
        problem is MobileException.AuthFailed || deviceAuthRejection.containsMatchIn(problem.message.orEmpty())
    }

private val deviceAuthRejection = Regex(
    "认证或准入失败|(?:认证|鉴权|身份验证)(?:失败|被拒绝)|拒绝接入|鉴权拒绝|认证拒绝|PIN\\s*(?:无效|错误|过期)|(?:密码|验证码|口令|凭据)(?:无效|错误|不正确|不匹配|已过期|过期)|" +
        "(?:invalid|incorrect|wrong|expired) (?:pin|password|credential)|(?:pin|password|credential) (?:invalid|expired|mismatch)|auth(?:entication)? (?:failed|denied|rejected)",
    RegexOption.IGNORE_CASE,
)
