package org.opengrind.push.relay

class Countdown(private val limitMs: Long, private val nowMs: () -> Long) {
	private val startedMs = nowMs()

	fun leftMs(): Long {
		val elapsedMs = (nowMs() - startedMs).coerceAtLeast(0L)
		return (limitMs.coerceAtLeast(0L) - elapsedMs).coerceAtLeast(0L)
	}
}
