package org.opengrind.voice

import org.junit.Assert.assertEquals
import org.junit.Test

class MicrophonePermissionTest {
	private class FakeMemory(override var wasEverRefused: Boolean = false) : MicrophonePermission.Memory

	private val memory = FakeMemory()

	private fun prompt(
		granted: Boolean = false,
		rationaleBefore: Boolean = false,
		rationaleAfter: Boolean = false,
		elapsedMs: Long = 3_000,
	): MicrophoneState {
		val permission = MicrophonePermission(memory)
		permission.onAsked(showsRationale = rationaleBefore, nowMs = 1_000)
		return permission.onAnswered(
			isGranted = granted,
			showsRationale = rationaleAfter,
			nowMs = 1_000 + elapsedMs,
		)
	}

	@Test
	fun `an accepted prompt is just granted whatever came before`() {
		for (rationaleBefore in listOf(true, false)) {
			for (elapsedMs in listOf(0L, 3_000L)) {
				assertEquals(
					MicrophoneState.JUST_GRANTED,
					prompt(granted = true, rationaleBefore = rationaleBefore, elapsedMs = elapsedMs),
				)
			}
		}
	}

	@Test
	fun `a first refusal can be asked again`() {
		assertEquals(MicrophoneState.DECLINED, prompt(rationaleAfter = true))
	}

	@Test
	fun `a fast refusal that can be asked again is not blocked`() {
		assertEquals(MicrophoneState.DECLINED, prompt(rationaleAfter = true, elapsedMs = 0))
	}

	@Test
	fun `a second refusal blocks the microphone`() {
		assertEquals(MicrophoneState.BLOCKED, prompt(rationaleBefore = true))
	}

	@Test
	fun `a blocked microphone is blocked however long the system takes to say so`() {
		prompt(rationaleAfter = true)
		prompt(rationaleBefore = true)
		for (elapsedMs in listOf(0L, 500L, 60_000L)) {
			assertEquals("$elapsedMs ms", MicrophoneState.BLOCKED, prompt(elapsedMs = elapsedMs))
		}
	}

	@Test
	fun `a refusal seen only before the prompt is remembered for the next one`() {
		MicrophonePermission(memory).onAsked(showsRationale = true, nowMs = 1_000)
		assertEquals(MicrophoneState.BLOCKED, prompt())
	}

	@Test
	fun `a refusal seen only after the prompt is remembered for the next one`() {
		prompt(rationaleAfter = true)
		assertEquals(MicrophoneState.BLOCKED, prompt())
	}

	@Test
	fun `a granted microphone forgets the refusals before it`() {
		prompt(rationaleAfter = true)
		prompt(rationaleBefore = true, granted = true)
		assertEquals(MicrophoneState.DECLINED, prompt())
	}

	@Test
	fun `a microphone allowed in the system settings forgets the refusals before it`() {
		prompt(rationaleAfter = true)
		MicrophonePermission(memory).onGranted()
		assertEquals(MicrophoneState.DECLINED, prompt())
	}

	@Test
	fun `without a known refusal an answer faster than any hand means no prompt was shown`() {
		assertEquals(MicrophoneState.BLOCKED, prompt(elapsedMs = 499))
	}

	@Test
	fun `a prompt dismissed by tapping outside can be asked again`() {
		assertEquals(MicrophoneState.DECLINED, prompt(elapsedMs = 500))
		assertEquals(MicrophoneState.DECLINED, prompt(elapsedMs = 500))
	}
}
