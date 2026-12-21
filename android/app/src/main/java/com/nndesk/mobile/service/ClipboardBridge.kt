// @author kongweiguang
package com.nndesk.mobile.service

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context

/**
 * 剪贴板隐私合规桥接服务。
 *
 * 设计约束：严禁后台定时器轮询剪贴板（防止触发 Android 12+ 剪贴板读取横幅刷屏）；
 * 仅在用户主动点击粘贴/同步操作或聚焦协助口令框时单次读取，并对远端回写文本去重防乒乓死循环。
 */
class ClipboardBridge(context: Context) {
    private val clipboardManager =
        context.applicationContext.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager

    @Volatile
    private var lastRemoteWrittenText: String? = null

    /**
     * 单次显式读取当前剪贴板纯文本内容；剪贴板为空或不可读时返回 `null`。
     */
    fun readPrimaryText(): String? {
        val cm = clipboardManager ?: return null
        if (!cm.hasPrimaryClip()) return null
        val item = cm.primaryClip?.getItemAt(0) ?: return null
        val text = item.text?.toString()
        return text?.takeIf { it.isNotEmpty() }
    }

    /**
     * 将本机操作结果（如节点 ID）写入系统剪贴板。
     */
    fun writeLocalText(label: String, text: String) {
        val cm = clipboardManager ?: return
        cm.setPrimaryClip(ClipData.newPlainText(label, text))
    }

    /**
     * 将远端电脑推送过来的文本同步写入手机剪贴板，并记录指纹防止反向回环重发。
     */
    fun applyRemoteClipboardText(text: String) {
        if (text.isEmpty() || text == lastRemoteWrittenText) return
        lastRemoteWrittenText = text
        val cm = clipboardManager ?: return
        cm.setPrimaryClip(ClipData.newPlainText("nnDesk Remote", text))
    }
}
