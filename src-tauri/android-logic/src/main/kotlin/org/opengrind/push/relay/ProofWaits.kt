package org.opengrind.push.relay

open class ProofWaits(private val clock: () -> Long) : EnrollmentWaits {
	protected val lock = Object()

	@Volatile
	final override var proofKeys: Set<RelayKey> = emptySet()

	@Volatile
	final override var cancelled = false
		private set

	private val proofs = mutableMapOf<RelayKey, RelayProof>()

	fun cancel() = offer { cancelled = true }

	fun proofArrived(content: ByteArray): Boolean {
		val envelope = SignedEnvelope.split(content) ?: return false
		val message = envelope.message() as? RelayProof ?: return false
		val signer = proofKeys.firstOrNull(envelope::verifiedBy) ?: return false
		offer { proofs[signer] = message }
		return true
	}

	final override fun nowMs(): Long = clock()

	final override fun pause(ms: Long): Boolean {
		await(ms) { null }
		return !cancelled
	}

	final override fun proof(timeoutMs: Long, skipping: Set<String>): RelayProof? = await(timeoutMs) {
		proofKeys.firstNotNullOfOrNull { key -> proofs[key]?.takeUnless { it.code in skipping } }
	}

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
