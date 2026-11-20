package org.opengrind.push

import android.os.SystemClock
import org.opengrind.push.relay.EnrollmentWaits
import org.opengrind.push.relay.RelayKey
import org.opengrind.push.relay.RelayProof
import org.opengrind.push.relay.SignedEnvelope

open class RelayWaits : EnrollmentWaits {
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

	final override fun nowMs(): Long = SystemClock.elapsedRealtime()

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
		val deadline = if (timeoutMs == Long.MAX_VALUE) Long.MAX_VALUE else nowMs() + timeoutMs
		synchronized(lock) {
			while (true) {
				if (cancelled) return null
				read()?.let { return it }
				val left = deadline - nowMs()
				if (left <= 0) return null
				lock.wait(left)
			}
		}
	}
}
