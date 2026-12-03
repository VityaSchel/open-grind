package org.opengrind.voice

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ScreenPresenceTest {
	private val presence = ScreenPresence<Any>()
	private val screen = Any()
	private val nextScreen = Any()

	@Test
	fun `nothing is visible before a screen started`() {
		assertNull(presence.visible)
	}

	@Test
	fun `a started screen is visible`() {
		presence.onStart(screen)
		assertEquals(screen, presence.visible)
	}

	@Test
	fun `a stopped screen is not visible`() {
		presence.onStart(screen)
		assertTrue(presence.onStop(screen))
		assertNull(presence.visible)
	}

	@Test
	fun `a screen whose window the system hid is not visible before it is stopped`() {
		presence.onStart(screen)
		assertTrue(presence.onWindowHidden(screen))
		assertNull(presence.visible)
		assertTrue(presence.onStop(screen))
	}

	@Test
	fun `a window that comes back without a stop makes the screen visible again`() {
		presence.onStart(screen)
		presence.onWindowHidden(screen)
		presence.onWindowShown(screen)
		assertEquals(screen, presence.visible)
	}

	@Test
	fun `a screen that starts again is visible before its window says so`() {
		presence.onStart(screen)
		presence.onStop(screen)
		assertFalse(presence.onWindowHidden(screen))
		presence.onStart(screen)
		assertEquals(screen, presence.visible)
	}

	@Test
	fun `a window that is shown before its screen started leaves it invisible`() {
		presence.onWindowShown(screen)
		assertNull(presence.visible)
	}

	@Test
	fun `an earlier screen that goes away leaves the one in front visible`() {
		presence.onStart(screen)
		presence.onStart(nextScreen)
		assertFalse(presence.onWindowHidden(screen))
		assertFalse(presence.onStop(screen))
		assertEquals(nextScreen, presence.visible)
	}

	@Test
	fun `an earlier screen whose window is shown does not bring back a hidden one`() {
		presence.onStart(screen)
		presence.onStart(nextScreen)
		presence.onWindowHidden(nextScreen)
		presence.onWindowShown(screen)
		assertNull(presence.visible)
	}
}
