package org.opengrind.update

class LiveSession {
	@Volatile
	private var live = NONE

	@Volatile
	private var prompted = NONE

	fun claim(sessionId: Int) {
		live = sessionId
	}

	fun release() {
		live = NONE
		prompted = NONE
	}

	fun markPrompted() {
		prompted = live
	}

	fun isLive(sessionId: Int): Boolean = sessionId != NONE && sessionId == live

	fun wasPrompted(sessionId: Int): Boolean = isLive(sessionId) && sessionId == prompted

	fun current(): Int? = live.takeIf { it != NONE }

	private companion object {
		const val NONE = -1
	}
}
