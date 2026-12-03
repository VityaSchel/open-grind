package org.opengrind.voice

import org.junit.Assert.assertEquals
import org.junit.Test

class CaptureEndTest {
	@Test
	fun `every end has its own code`() {
		val codes = CaptureEnd.values().map { it.code }
		assertEquals(codes.size, codes.toSet().size)
	}

	@Test
	fun `a dead audio object is a lost device`() {
		assertEquals(CaptureEnd.DEVICE_LOST, CaptureEnd.ofReadError(-6))
	}

	@Test
	fun `any other read error is a failure`() {
		for (code in listOf(-1, -2, -3)) {
			assertEquals(CaptureEnd.FAILED, CaptureEnd.ofReadError(code))
		}
	}
}
