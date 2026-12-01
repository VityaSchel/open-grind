package org.opengrind.voice

enum class RecordingOp {
	ALLOWED,
	SILENCED,
	REFUSED,
	;

	companion object {
		private const val MODE_IGNORED = 1
		private const val MODE_ERRORED = 2

		fun of(mode: Int): RecordingOp = when (mode) {
			MODE_IGNORED -> SILENCED
			MODE_ERRORED -> REFUSED
			else -> ALLOWED
		}
	}
}
