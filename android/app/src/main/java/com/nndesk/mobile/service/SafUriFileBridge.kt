// @author kongweiguang
package com.nndesk.mobile.service

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import androidx.core.content.FileProvider
import java.io.File
import java.util.UUID

/**
 * 已缓存就绪的待上传本地文件描述。
 */
data class StagedUploadFile(
    val localFile: File,
    val displayName: String,
    val sizeBytes: Long,
)

/**
 * Android SAF（`content://` 文档选择器）与 `FileProvider` 系统分享桥接工具。
 *
 * 设计原因：避免申请 `MANAGE_EXTERNAL_STORAGE` 流氓全盘权限，
 * 将系统选择器授权的单次 `Uri` 安全转存至应用专属 `cacheDir` 供底层流式分块发送/BLAKE3 校验，
 * 并在上传终态（完成/取消/失败）及下载写回后立即回收临时文件，同时在冷启动异步清理超过 1 小时的陈旧残留。
 */
class SafUriFileBridge(context: Context) {
    private val appContext = context.applicationContext
    private val cacheRootDir = appContext.cacheDir
    private val uploadStagingDir = File(cacheRootDir, "transfers/upload")
    private val downloadStagingDir = File(cacheRootDir, "transfers/download")

    /**
     * 读取 SAF `Uri` 元数据并流式落盘至临时上传目录（须在后台 IO 线程调用）。
     * 若中途发生读取或写入异常，立即清理半成品文件杜绝残留。
     */
    fun stageUploadUri(uri: Uri, targetFileOverride: File? = null): StagedUploadFile {
        if (!uploadStagingDir.exists()) uploadStagingDir.mkdirs()
        val displayName = sanitizeFileName(queryDisplayName(uri) ?: "upload_${System.currentTimeMillis()}")
        val uniqueFile = targetFileOverride ?: File(uploadStagingDir, "${UUID.randomUUID()}_$displayName")
        uniqueFile.parentFile?.let { parent -> if (!parent.exists()) parent.mkdirs() }
        try {
            val resolver = appContext.contentResolver
            val input = resolver.openInputStream(uri)
                ?: throw IllegalStateException("无法读取所选手机文件：$displayName")
            input.use { inStream ->
                uniqueFile.outputStream().use { outStream ->
                    inStream.copyTo(outStream, DEFAULT_BUFFER_SIZE)
                }
            }
            return StagedUploadFile(
                localFile = uniqueFile,
                displayName = displayName,
                sizeBytes = uniqueFile.length(),
            )
        } catch (err: Throwable) {
            deleteStagedFile(uniqueFile)
            throw err
        }
    }

    /**
     * 为即将下载的远端文件分配安全的受控缓存目标路径。
     */
    fun prepareDownloadCacheFile(remoteFileName: String): File {
        if (!downloadStagingDir.exists()) downloadStagingDir.mkdirs()
        val safeName = sanitizeFileName(remoteFileName)
        return File(downloadStagingDir, "${UUID.randomUUID()}_$safeName")
    }

    /**
     * 立即安全删除位于应用 `cacheDir` 管控范围内的临时上传/下载文件及其 `.nndpart` 分片文件。
     */
    fun deleteStagedFile(file: File?): Boolean =
        safeDeleteUnderRoot(cacheRootDir, file)

    /**
     * 扫描上传与下载缓存目录，异步清理遗留超过 [maxAgeMillis]（默认 1 小时）的陈旧临时文件。
     */
    fun cleanupStaleTransferCache(
        maxAgeMillis: Long = STALE_CACHE_MAX_AGE_MS,
        nowMillis: Long = System.currentTimeMillis(),
    ): Int {
        var deletedCount = 0
        deletedCount += purgeStaleFilesInDirectory(uploadStagingDir, maxAgeMillis, nowMillis)
        deletedCount += purgeStaleFilesInDirectory(downloadStagingDir, maxAgeMillis, nowMillis)
        return deletedCount
    }

    /**
     * 在远端文件下载并完成 BLAKE3 校验后，将内容写入用户在 SAF `CreateDocument` 选定的目标 `Uri`。
     */
    fun copyFileToSafUri(sourceFile: File, destinationUri: Uri) {
        val output = appContext.contentResolver.openOutputStream(destinationUri, "wt")
            ?: throw IllegalStateException("无法打开手机保存位置写入流")
        sourceFile.inputStream().use { inStream ->
            output.use { outStream ->
                inStream.copyTo(outStream, DEFAULT_BUFFER_SIZE)
            }
        }
    }


    /**
     * 通过 `FileProvider` 安全暴露受控文件并拉起系统分享菜单。
     */
    fun shareLocalFile(
        file: File,
        mimeType: String = "*/*",
        chooserTitle: String = "分享文件",
    ) {
        val contentUri = FileProvider.getUriForFile(
            appContext,
            "${appContext.packageName}.fileprovider",
            file,
        )
        val sendIntent = Intent(Intent.ACTION_SEND).apply {
            type = mimeType
            putExtra(Intent.EXTRA_STREAM, contentUri)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        val chooser = Intent.createChooser(sendIntent, chooserTitle).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        appContext.startActivity(chooser)
    }

    private fun queryDisplayName(uri: Uri): String? {
        if (uri.scheme == "file") return uri.lastPathSegment
        return runCatching {
            appContext.contentResolver.query(
                uri,
                arrayOf(OpenableColumns.DISPLAY_NAME),
                null,
                null,
                null,
            )?.use { cursor ->
                val idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (idx >= 0 && cursor.moveToFirst()) cursor.getString(idx) else null
            }
        }.getOrNull() ?: uri.lastPathSegment
    }

    companion object {
        /** 陈旧上传/下载临时缓存保留上限：1 小时（毫秒）。 */
        const val STALE_CACHE_MAX_AGE_MS: Long = 60L * 60L * 1_000L

        /**
         * 清洗外部文件名中的路径分隔符与 `..` 序列，防止路径穿越风险。
         */
        fun sanitizeFileName(raw: String): String {
            val base = raw.trim()
                .substringAfterLast('/')
                .substringAfterLast('\\')
                .replace("..", "_")
                .replace(Regex("""[\u0000-\u001F]"""), "")
                .trim()
            return base.ifEmpty { "file.bin" }
        }

        /**
         * 仅当目标文件规范路径严格位于 [rootDir] 内部时执行删除，并连带清理同名 `.nndpart` 临时文件。
         */
        fun safeDeleteUnderRoot(rootDir: File, target: File?): Boolean {
            if (target == null) return false
            return runCatching {
                val canonicalRoot = rootDir.canonicalFile.path
                val canonicalTarget = target.canonicalFile
                val prefix = if (canonicalRoot.endsWith(File.separator)) {
                    canonicalRoot
                } else {
                    canonicalRoot + File.separator
                }
                if (!canonicalTarget.path.startsWith(prefix)) {
                    return false
                }
                val partSibling = File(canonicalTarget.parentFile, "${canonicalTarget.name}.nndpart")
                val partDeleted = if (partSibling.exists()) partSibling.delete() else false
                val mainDeleted = if (canonicalTarget.exists() && canonicalTarget.isFile) {
                    canonicalTarget.delete()
                } else {
                    false
                }
                mainDeleted || partDeleted
            }.getOrDefault(false)
        }

        /**
         * 递归清理目录中最后修改时间早于 `nowMillis - maxAgeMillis` 的陈旧临时文件。
         */
        fun purgeStaleFilesInDirectory(
            directory: File,
            maxAgeMillis: Long,
            nowMillis: Long = System.currentTimeMillis(),
        ): Int {
            if (!directory.exists() || !directory.isDirectory) return 0
            val cutoff = nowMillis - maxAgeMillis.coerceAtLeast(0L)
            var deleted = 0
            val children = directory.listFiles() ?: return 0
            for (child in children) {
                if (child.isDirectory) {
                    deleted += purgeStaleFilesInDirectory(child, maxAgeMillis, nowMillis)
                } else if (child.isFile && child.lastModified() <= cutoff) {
                    if (runCatching { child.delete() }.getOrDefault(false)) {
                        deleted += 1
                    }
                }
            }
            return deleted
        }
    }
}
