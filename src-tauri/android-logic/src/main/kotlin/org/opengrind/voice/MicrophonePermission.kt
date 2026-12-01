package org.opengrind.voice

class MicrophonePermission(private val memory: Memory) {
	interface Memory {
		var wasEverRefused: Boolean
	}

	private var askedAtMs = 0L

	fun onGranted() {
		memory.wasEverRefused = false
	}

	fun onAsked(showsRationale: Boolean, nowMs: Long) {
		if (showsRationale) memory.wasEverRefused = true
		askedAtMs = nowMs
	}

	fun onAnswered(isGranted: Boolean, showsRationale: Boolean, nowMs: Long): MicrophoneState = when {
		isGranted -> {
			onGranted()
			MicrophoneState.JUST_GRANTED
		}
		showsRationale -> {
			memory.wasEverRefused = true
			MicrophoneState.DECLINED
		}
		memory.wasEverRefused -> MicrophoneState.BLOCKED
		nowMs - askedAtMs < FASTEST_ANSWER_BY_HAND_MS -> MicrophoneState.BLOCKED
		else -> MicrophoneState.DECLINED
	}

	private companion object {
		const val FASTEST_ANSWER_BY_HAND_MS = 500L
	}
}
