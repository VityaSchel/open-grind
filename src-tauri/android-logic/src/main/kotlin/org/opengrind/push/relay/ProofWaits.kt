package org.opengrind.push.relay

open class ProofWaits(private val clock: () -> Long) : EnrollmentWaits {
	protected val lock = Object()

	@Volatile
	var relayKey: RelayKey? = null

	@Volatile
	final override var cancelled = false
		private set

	private var proof: RelayProof? = null

	fun cancel() = offer { cancelled = true }

	fun proofArrived(content: ByteArray): Boolean {
		val key = relayKey ?: return false
		val envelope = SignedEnvelope.split(content) ?: return false
		val message = envelope.message() as? RelayProof ?: return false
		if (!envelope.verifiedBy(key)) return false
		offer { proof = message }
		return true
	}

	final override fun nowMs(): Long = clock()

	final override fun pause(ms: Long): Boolean {
		await(ms) { null }
		return !cancelled
	}

	final override fun proof(timeoutMs: Long): RelayProof? = await(timeoutMs) { proof }

	protected fun offer(change: () -> Unit) = synchronized(lock) {
		change()
		lock.notifyAll()
	}

	protected fun <T> await(timeoutMs: Long, read: () -> T?): T? {
		val countdown = Countdown(timeoutMs, ::nowMs)
		synchronized(lock) {
			while (true) {
				if (cancelled) return null
				read()?.let { return it }
				val leftMs = countdown.leftMs()
				if (leftMs <= 0) return null
				lock.wait(leftMs)
			}
		}
	}
}
