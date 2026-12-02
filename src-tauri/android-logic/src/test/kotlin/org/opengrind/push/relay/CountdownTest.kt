package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Test

class CountdownTest {
	private var now = 1_000L

	private fun countdown(limitMs: Long) = Countdown(limitMs) { now }

	@Test
	fun `the time left falls with the clock and stops at zero`() {
		val countdown = countdown(5_000)
		assertEquals(5_000L, countdown.leftMs())
		now += 4_999
		assertEquals(1L, countdown.leftMs())
		now += 1
		assertEquals(0L, countdown.leftMs())
		now += Int.MAX_VALUE
		assertEquals(0L, countdown.leftMs())
	}

	@Test
	fun `a limit near the largest one never overflows`() {
		for (limit in listOf(Long.MAX_VALUE, Long.MAX_VALUE - 1, Long.MAX_VALUE - now, Long.MAX_VALUE - now + 1)) {
			now = 1_000L
			val countdown = countdown(limit)
			assertEquals(limit, countdown.leftMs())
			now += 10
			assertEquals(limit - 10, countdown.leftMs())
		}
	}

	@Test
	fun `a clock near the largest one never overflows`() {
		now = Long.MAX_VALUE - 5
		val countdown = countdown(Long.MAX_VALUE)
		now = Long.MAX_VALUE
		assertEquals(Long.MAX_VALUE - 5, countdown.leftMs())
	}

	@Test
	fun `a zero or negative limit is already over`() {
		for (limit in listOf(0L, -1L, Long.MIN_VALUE)) {
			assertEquals(0L, countdown(limit).leftMs())
		}
	}

	@Test
	fun `a clock that steps back never adds time`() {
		val countdown = countdown(5_000)
		now -= 900
		assertEquals(5_000L, countdown.leftMs())
	}
}
