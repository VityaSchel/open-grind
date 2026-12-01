package org.opengrind.push.relay

interface EnrollmentWaits {
	val cancelled: Boolean

	var proofKeys: Set<RelayKey>

	fun nowMs(): Long

	fun pause(ms: Long): Boolean

	fun proof(timeoutMs: Long): RelayProof?
}

sealed interface Enrolled {
	class Ready(val fcmToken: String?, val proofTs: Long, val keys: ServerKeys? = null) : Enrolled

	class Failed(val outcome: ServerOutcome, val confirmed: Boolean) : Enrolled

	data object ProofMissing : Enrolled

	class Cancelled(val confirmed: Boolean) : Enrolled
}

val Enrolled.leavesRecord: Boolean
	get() = when (this) {
		is Enrolled.Cancelled -> confirmed
		is Enrolled.Failed -> confirmed && outcome !in UNREACHABLE_RECORD
		is Enrolled.Ready, Enrolled.ProofMissing -> false
	}

private val UNREACHABLE_RECORD = setOf(
	ServerOutcome.Unverified,
	ServerOutcome.Outdated,
	ServerOutcome.Gone,
	ServerOutcome.CredentialRejected,
)

class RelayEnroller(
	private val server: PushServerCalls,
	private val waits: EnrollmentWaits,
	private val sendWindowMs: Long = SEND_WINDOW_MS,
	private val beforeConfirm: () -> Boolean = { true },
) {
	fun enroll(enrollment: RelayEnrollment): Enrolled = proven({ server.enroll(enrollment) }, refusal = null) { proof, _ ->
		if (!beforeConfirm()) return@proven Enrolled.Cancelled(confirmed = false)
		val reply = retrying(window = CONFIRM_WINDOW_MS) { server.confirm(enrollment, proof.code) }
			?: return@proven Enrolled.Cancelled(confirmed = false)
		if (reply.outcome != ServerOutcome.Done) return@proven Enrolled.Failed(reply.outcome, confirmed = false)
		when (reply.state) {
			RecordState.Ready -> reply.fcmToken?.let { Enrolled.Ready(it, proof.ts) } ?: polled(enrollment, proof)
			RecordState.Registering, null -> polled(enrollment, proof)
			RecordState.Rejected -> Enrolled.Failed(ServerOutcome.Refused, confirmed = true)
		}
	}

	fun move(
		current: RelayEnrollment,
		next: RelayEnrollment,
		refusal: ((ServerKeys) -> ServerOutcome?)?,
	): Enrolled =
		proven({ server.update(current, next) }, refusal) { proof, keys ->
			val reply = retrying(window = CONFIRM_WINDOW_MS) { server.confirm(next, proof.code) }
				?: return@proven Enrolled.Cancelled(confirmed = false)
			if (reply.outcome == ServerOutcome.Done) {
				Enrolled.Ready(reply.fcmToken, proof.ts, keys)
			} else {
				Enrolled.Failed(reply.outcome, confirmed = false)
			}
		}

	private fun proven(
		send: () -> ServerReply,
		refusal: ((ServerKeys) -> ServerOutcome?)?,
		then: (RelayProof, ServerKeys?) -> Enrolled,
	): Enrolled {
		val sent = retrying(window = sendWindowMs, call = send) ?: return Enrolled.Cancelled(confirmed = false)
		if (sent.outcome != ServerOutcome.Done) return Enrolled.Failed(sent.outcome, confirmed = false)
		val keys = sent.keys.takeIf { refusal != null }
		if (keys != null) {
			refusal?.invoke(keys)?.let { return Enrolled.Failed(it, confirmed = false) }
			waits.proofKeys = setOf(keys.relayKey)
		}
		val proof = waits.proof(PROOF_WAIT_MS)
		return when {
			waits.cancelled -> Enrolled.Cancelled(confirmed = false)
			proof == null -> Enrolled.ProofMissing
			else -> then(proof, keys)
		}
	}

	private fun polled(enrollment: RelayEnrollment, proof: RelayProof): Enrolled {
		for (delay in LOOKUP_DELAYS_MS) {
			if (!waits.pause(delay)) return Enrolled.Cancelled(confirmed = true)
			val reply = server.lookup(enrollment.record)
			when (reply.outcome) {
				ServerOutcome.Done -> when (reply.state) {
					RecordState.Ready -> reply.fcmToken?.let { return Enrolled.Ready(it, proof.ts) }
					RecordState.Rejected -> return Enrolled.Failed(ServerOutcome.Refused, confirmed = true)
					RecordState.Registering, null -> Unit
				}
				is ServerOutcome.Retry -> Unit
				else -> return Enrolled.Failed(reply.outcome, confirmed = true)
			}
		}
		return Enrolled.Ready(fcmToken = null, proofTs = proof.ts)
	}

	private fun retrying(window: Long, call: () -> ServerReply): ServerReply? {
		val countdown = Countdown(window, waits::nowMs)
		var backoff = FIRST_BACKOFF_MS
		while (true) {
			val reply = call()
			val retry = reply.outcome as? ServerOutcome.Retry ?: return reply
			val wait = retry.afterMs?.takeIf { it > 0 }?.coerceAtLeast(MIN_SERVER_WAIT_MS) ?: backoff
			backoff = minOf(backoff * 2, MAX_BACKOFF_MS)
			if (wait > countdown.leftMs()) return reply
			if (!waits.pause(wait)) return null
		}
	}

	companion object {
		const val SEND_WINDOW_MS = 120_000L
		const val CONFIRM_WINDOW_MS = 60_000L
		const val PROOF_WAIT_MS = 60_000L
		const val FIRST_BACKOFF_MS = 2_000L
		const val MAX_BACKOFF_MS = 16_000L
		const val MIN_SERVER_WAIT_MS = 1_000L
		val LOOKUP_DELAYS_MS = listOf(2_000L, 4_000L, 8_000L, 16_000L, 32_000L)
	}
}
