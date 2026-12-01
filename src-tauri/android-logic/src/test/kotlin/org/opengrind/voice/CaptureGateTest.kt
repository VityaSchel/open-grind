package org.opengrind.voice

import org.junit.Assert.assertEquals
import org.junit.Assert.fail
import org.junit.Test
import org.opengrind.voice.CaptureGate.Verdict

class CaptureGateTest {
	private val gate = CaptureGate(startedAtMs = 1_000)

	@Test
	fun `audio passes as soon as the system says it is not silenced`() {
		assertEquals(Verdict.PASS_ON, gate.verdict(nowMs = 1_000) { false })
	}

	@Test
	fun `audio is held back while the system has not registered the recording`() {
		assertEquals(Verdict.HOLD_BACK, gate.verdict(nowMs = 1_000) { null })
		assertEquals(Verdict.HOLD_BACK, gate.verdict(nowMs = 1_249) { null })
	}

	@Test
	fun `audio passes when the system never registers the recording`() {
		assertEquals(Verdict.PASS_ON, gate.verdict(nowMs = 1_250) { null })
	}

	@Test
	fun `a recording silenced from the start never passes audio`() {
		gate.verdict(nowMs = 1_000) { null }
		assertEquals(Verdict.SILENCED, gate.verdict(nowMs = 1_010) { true })
	}

	@Test
	fun `the system is asked on every read until audio passes`() {
		gate.verdict(nowMs = 1_000) { null }
		assertEquals(Verdict.PASS_ON, gate.verdict(nowMs = 1_001) { false })
	}

	@Test
	fun `the system is not asked again before the interval is over`() {
		gate.verdict(nowMs = 1_000) { false }
		assertEquals(
			Verdict.PASS_ON,
			gate.verdict(nowMs = 1_249) {
				fail("asked too early")
				null
			},
		)
	}

	@Test
	fun `a recording silenced later is noticed after the interval`() {
		gate.verdict(nowMs = 1_000) { false }
		assertEquals(Verdict.SILENCED, gate.verdict(nowMs = 1_250) { true })
	}

	@Test
	fun `a recording the system forgets keeps passing audio`() {
		gate.verdict(nowMs = 1_000) { false }
		assertEquals(Verdict.PASS_ON, gate.verdict(nowMs = 1_250) { null })
	}

	@Test
	fun `a silenced recording stays silenced`() {
		gate.verdict(nowMs = 1_000) { true }
		assertEquals(Verdict.SILENCED, gate.verdict(nowMs = 9_000) { false })
	}
}
