package org.opengrind.voice

enum class CaptureEnd(val code: Int) {
	NO_MICROPHONE(1),
	BLOCKED(2),
	MUTED(3),
	BUSY(4),
	SILENCED(5),
	HIDDEN(6),
	DEVICE_LOST(7),
	INTERRUPTED(8),
	FAILED(9),
	;

	companion object {
		private const val ERROR_DEAD_OBJECT = -6

		fun ofReadError(code: Int): CaptureEnd =
			if (code == ERROR_DEAD_OBJECT) DEVICE_LOST else FAILED
	}
}
