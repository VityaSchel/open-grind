package org.opengrind.push.relay

data class ReenrollRun(val number: Long, val since: Long, val tries: Long)

class ReenrollPlan(
	private val ledger: RelayLedger,
	private val nowSeconds: () -> Long,
	private val random: () -> Double,
) {
	fun firstTryDelayMs(): Long = FIRST_TRY_MS + (random() * FIRST_TRY_SPREAD_MS).toLong()

	fun retryDelayMs(run: ReenrollRun, askedMs: Long?): Long? {
		val delay = maxOf(backoffMs(run.tries), askedMs?.let(::noSoonerThan) ?: 0L)
		val triedAt = nowSeconds() + delay / MS_PER_SECOND
		return delay.takeIf { triedAt <= run.since + WINDOW_SECONDS }
	}

	fun active(): ReenrollRun? = ledger.reenrollRun()?.takeIf { nowSeconds() <= it.since + WINDOW_SECONDS }

	fun firstTryPending(run: ReenrollRun): Boolean =
		run.tries == 0L && nowSeconds() - run.since in 0 until (FIRST_TRY_MS + FIRST_TRY_SPREAD_MS) / MS_PER_SECOND

	private fun backoffMs(tries: Long): Long {
		val full = FIRST_BACKOFF_MS shl minOf(tries, BACKOFF_DOUBLINGS).toInt()
		return full / 2 + (random() * full).toLong()
	}

	private fun noSoonerThan(askedMs: Long): Long = askedMs + (random() * (askedMs / 2)).toLong()

	companion object {
		const val FIRST_TRY_MS = 60_000L
		const val FIRST_TRY_SPREAD_MS = 240_000L
		const val FIRST_BACKOFF_MS = 60_000L
		const val BACKOFF_DOUBLINGS = 5L
		const val WINDOW_SECONDS = 4 * 60 * 60L
		private const val MS_PER_SECOND = 1_000L
	}
}
