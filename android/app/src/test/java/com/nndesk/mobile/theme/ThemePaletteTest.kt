// @author kongweiguang
package com.nndesk.mobile.theme

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ThemePaletteTest {

    @Test
    fun `resolves light and dark theme modes deterministically`() {
        assertFalse(resolveIsDarkTheme(NnDeskThemeMode.LIGHT, systemInDarkTheme = true))
        assertTrue(resolveIsDarkTheme(NnDeskThemeMode.DARK, systemInDarkTheme = false))
        assertTrue(resolveIsDarkTheme(NnDeskThemeMode.SYSTEM, systemInDarkTheme = true))
        assertFalse(resolveIsDarkTheme(NnDeskThemeMode.SYSTEM, systemInDarkTheme = false))
    }

    @Test
    fun `motion token respects reduceMotion flag`() {
        assertEquals(UI_TRANSITION_DURATION_MS, NnDeskMotion(reduceMotion = false).transitionDurationMs)
        assertEquals(0, NnDeskMotion(reduceMotion = true).transitionDurationMs)
    }

    @Test
    fun `packs RGBA cursor pixel to ARGB_8888 integer accurately`() {
        val packed = NnDeskPalette.packCursorArgb(r = 0x12, g = 0x34, b = 0x56, a = 0xAB)
        assertEquals(0xAB123456.toInt(), packed)
    }
}
