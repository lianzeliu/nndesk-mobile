// @author kongweiguang
package com.nndesk.mobile.console

import com.nndesk.mobile.service.SafUriFileBridge
import com.nndesk.mobile.theme.NnDeskPalette
import com.nndesk.mobile.theme.NnDeskThemeMode
import com.nndesk.mobile.theme.resolveIsDarkTheme
import com.nndesk.mobile.theme.shouldUseLightSystemBarAppearance
import java.io.File
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ConsoleThemeAndCacheHygieneTest {

    @Test
    fun `manual dark theme on light OS flips system bar appearance to white icons`() {
        // P0 场景：系统处于浅色模式 (systemInDarkTheme = false)，应用内手动切换为深色 (DARK)
        val appIsDark = resolveIsDarkTheme(
            themeMode = NnDeskThemeMode.DARK,
            systemInDarkTheme = false,
        )
        assertTrue(appIsDark)
        // isAppearanceLightStatusBars / NavigationBars 必须为 false（渲染浅白色时钟与电量图标）
        assertFalse(shouldUseLightSystemBarAppearance(appIsDark))

        // 反向场景：系统处于深色模式 (systemInDarkTheme = true)，应用内手动切换为浅色 (LIGHT)
        val appIsLight = resolveIsDarkTheme(
            themeMode = NnDeskThemeMode.LIGHT,
            systemInDarkTheme = true,
        )
        assertFalse(appIsLight)
        assertTrue(shouldUseLightSystemBarAppearance(appIsLight))
    }

    @Test
    fun `palette provides semantic online status tokens in both themes`() {
        for (scheme in listOf(NnDeskPalette.light(), NnDeskPalette.dark())) {
            assertTrue(scheme.statusPillColors(true).second == scheme.success)
            assertTrue(scheme.successPillBg.alpha in 0.11f..0.17f)
        }
    }

    @Test
    fun `safeDeleteUnderRoot deletes staged upload and nndpart while blocking outside paths`() {
        val tempRoot = Files.createTempDirectory("nndesk-cache-test").toFile()
        val outsideRoot = Files.createTempDirectory("nndesk-outside-test").toFile()
        try {
            val uploadDir = File(tempRoot, "transfers/upload").apply { mkdirs() }
            val staged = File(uploadDir, "uuid_demo.mp4").apply { writeText("video-bytes") }
            val partSibling = File(uploadDir, "uuid_demo.mp4.nndpart").apply { writeText("partial") }
            val outsideFile = File(outsideRoot, "keep.txt").apply { writeText("do-not-delete") }

            // 拒绝删除 cacheDir 之外的文件
            assertFalse(SafUriFileBridge.safeDeleteUnderRoot(tempRoot, outsideFile))
            assertTrue(outsideFile.exists())

            // 删除受控上传临时文件及其同名 .nndpart 分片
            assertTrue(SafUriFileBridge.safeDeleteUnderRoot(tempRoot, staged))
            assertFalse(staged.exists())
            assertFalse(partSibling.exists())
        } finally {
            tempRoot.deleteRecursively()
            outsideRoot.deleteRecursively()
        }
    }

    @Test
    fun `purgeStaleFilesInDirectory removes files older than 1 hour and preserves active files`() {
        val tempRoot = Files.createTempDirectory("nndesk-stale-purge").toFile()
        try {
            val now = 1_750_000_000_000L
            val uploadDir = File(tempRoot, "transfers/upload").apply { mkdirs() }

            val staleFile = File(uploadDir, "stale_2h_ago.bin").apply {
                writeText("old")
                setLastModified(now - SafUriFileBridge.STALE_CACHE_MAX_AGE_MS - 60_000L)
            }
            val freshFile = File(uploadDir, "active_5m_ago.bin").apply {
                writeText("fresh")
                setLastModified(now - 5L * 60_000L)
            }

            val purged = SafUriFileBridge.purgeStaleFilesInDirectory(
                directory = uploadDir,
                maxAgeMillis = SafUriFileBridge.STALE_CACHE_MAX_AGE_MS,
                nowMillis = now,
            )
            assertEquals(1, purged)
            assertFalse(staleFile.exists())
            assertTrue(freshFile.exists())
        } finally {
            tempRoot.deleteRecursively()
        }
    }
}
