package org.opengrind.voice

import org.junit.Assert.assertEquals
import org.junit.Test

class RecordingOpTest {
	private companion object {
		const val MODE_ALLOWED = 0
		const val MODE_IGNORED = 1
		const val MODE_ERRORED = 2
		const val MODE_DEFAULT = 3
		const val MODE_FOREGROUND = 4
	}

	@Test
	fun `an ignored recording would be silent`() {
		assertEquals(RecordingOp.SILENCED, RecordingOp.of(MODE_IGNORED))
	}

	@Test
	fun `a recording that would fail is refused`() {
		assertEquals(RecordingOp.REFUSED, RecordingOp.of(MODE_ERRORED))
	}

	@Test
	fun `any other mode leaves the decision to the permission`() {
		for (mode in listOf(MODE_ALLOWED, MODE_DEFAULT, MODE_FOREGROUND)) {
			assertEquals("mode $mode", RecordingOp.ALLOWED, RecordingOp.of(mode))
		}
	}
}
