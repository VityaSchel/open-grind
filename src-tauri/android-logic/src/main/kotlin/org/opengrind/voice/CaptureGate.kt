package org.opengrind.voice

class CaptureGate(private val startedAtMs: Long) {
	enum class Verdict { HOLD_BACK, PASS_ON, SILENCED }

	private var verdict = Verdict.HOLD_BACK
	private var nextLookMs = startedAtMs

	fun verdict(nowMs: Long, isSilenced: () -> Boolean?): Verdict {
		if (verdict == Verdict.SILENCED || nowMs < nextLookMs) return verdict
		verdict = when (isSilenced()) {
			true -> Verdict.SILENCED
			false -> Verdict.PASS_ON
			null -> if (nowMs - startedAtMs >= UNKNOWN_GRACE_MS) Verdict.PASS_ON else verdict
		}
		nextLookMs = if (verdict == Verdict.PASS_ON) nowMs + LOOK_AGAIN_MS else nowMs
		return verdict
	}

	private companion object {
		const val UNKNOWN_GRACE_MS = 250L
		const val LOOK_AGAIN_MS = 250L
	}
}
