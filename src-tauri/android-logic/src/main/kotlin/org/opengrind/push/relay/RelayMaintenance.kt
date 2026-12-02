package org.opengrind.push.relay

import org.opengrind.push.RelayBreak
import org.opengrind.push.RelayOutcome
import org.opengrind.push.RelayStop

enum class Upkeep(val stop: RelayStop? = null) {
	Done,
	Retry,
	Unverified(RelayStop.Unverified),
	Outdated(RelayStop.Outdated),
	Gone,
	Paused,
}

class RelayMaintenance(
	private val ledger: RelayLedger,
	private val server: AttestablePushServer,
	private val settled: () -> Boolean,
) {
	fun moveEndpoint(waits: EnrollmentWaits): Upkeep {
		if (!settled()) return Upkeep.Retry
		if (ledger.broken() != RelayBreak.EndpointChanged) return Upkeep.Done
		val instance = ledger.instance() ?: return Upkeep.Done
		val current = ledger.enrollment()
		val next = ledger.nextEnrollment()
		if (current == null || next == null) {
			ledger.replaceBreak(instance, from = RelayBreak.EndpointChanged, to = RelayBreak.Unregistered)
			return Upkeep.Done
		}
		waits.proofKeys = ledger.proofKeys()
		return when (val moved = RelayEnroller(server, waits).move(current, next, refusal(instance))) {
			is Enrolled.Ready -> {
				val candidate = ledger.candidate()?.takeIf { it == moved.keys?.relayKey }
				ledger.endpointMoved(instance, next, moved.fcmToken, repinned = candidate)
				Upkeep.Done
			}
			is Enrolled.Failed -> settled(instance, next, moved.outcome)
			Enrolled.ProofMissing, is Enrolled.Cancelled -> Upkeep.Retry
		}
	}

	fun check(force: Boolean): Upkeep {
		if (!settled()) return Upkeep.Retry
		val instance = ledger.instance() ?: return Upkeep.Done
		val pinned = ledger.relayKey() ?: return Upkeep.Done
		if (!ledger.checkDue(if (force) CHECK_SPACING_SECONDS else CHECK_INTERVAL_SECONDS)) return Upkeep.Done
		if (ledger.checkPutOff()) return Upkeep.Retry
		if (server.attested) return recorded(lookedUpUnder(instance))
		when (val outcome = server.check(pinned).outcome) {
			ServerOutcome.Done -> ledger.clearBreak(instance, RelayBreak.RelayKeyChanged)
			ServerOutcome.KeysChanged -> ledger.markBroken(RelayBreak.RelayKeyChanged, instance)
			ServerOutcome.Unverified -> return Upkeep.Unverified
			ServerOutcome.Outdated -> return Upkeep.Outdated
			else -> return putOff(outcome)
		}
		return recorded(lookedUp(instance))
	}

	fun unenrollOrphans(): RelayOutcome {
		var retry = false
		for (record in ledger.orphanedRecords()) {
			if (record !in ledger.orphanedRecords()) continue
			when (server.unenroll(record).outcome) {
				is ServerOutcome.Retry, ServerOutcome.Paused -> retry = true
				ServerOutcome.Unverified, ServerOutcome.Outdated -> Unit
				else -> ledger.recordUnenrolled(record)
			}
		}
		return if (retry) RelayOutcome.Failed else RelayOutcome.Done
	}

	private fun refusal(instance: String): ((ServerKeys) -> ServerOutcome?)? {
		if (!server.attested) return null
		return { keys ->
			when {
				ledger.vapidKeyDiffers(instance, keys, gone = false) -> ServerOutcome.Retry(afterMs = null)
				ledger.liveUnder(keys).broken != null -> ServerOutcome.KeysChanged
				else -> null
			}
		}
	}

	private fun recorded(checked: Upkeep): Upkeep {
		when (checked) {
			Upkeep.Done, Upkeep.Gone, Upkeep.Paused -> ledger.recordChecked()
			Upkeep.Retry, Upkeep.Unverified, Upkeep.Outdated -> Unit
		}
		return checked
	}

	private fun lookedUp(instance: String): Upkeep {
		if (ledger.broken() != null) return Upkeep.Done
		val enrollment = ledger.enrollment() ?: return Upkeep.Done
		val reply = server.lookup(enrollment.record)
		when (reply.outcome) {
			ServerOutcome.Done -> when (reply.state) {
				RecordState.Ready -> reply.fcmToken?.let { token -> served(enrollment)?.let { ledger.adoptToken(it, token) } }
				RecordState.Rejected -> ledger.markBroken(RelayBreak.RecordGone, instance)
				RecordState.Registering, null -> Unit
			}
			ServerOutcome.Gone -> return if (ledger.enrollment() == enrollment) Upkeep.Gone else Upkeep.Done
			ServerOutcome.CredentialRejected -> ledger.markBroken(RelayBreak.CredentialRejected, instance)
			ServerOutcome.Unverified -> return Upkeep.Unverified
			ServerOutcome.Outdated -> return Upkeep.Outdated
			is ServerOutcome.Retry -> return putOff(reply.outcome)
			else -> Unit
		}
		return Upkeep.Done
	}

	private fun lookedUpUnder(instance: String): Upkeep {
		val enrollment = ledger.enrollment() ?: return Upkeep.Done
		val reply = server.lookup(enrollment.record)
		if (reply.outcome == ServerOutcome.Paused) return paused()
		if (passedTheCheck(reply.outcome)) ledger.resume()
		val gone = reply.outcome == ServerOutcome.Gone
		if (reply.answeredUnder?.let { ledger.vapidKeyDiffers(instance, it, gone) } == true) return Upkeep.Done
		val under = reply.keys?.let(ledger::liveUnder)
		if (reply.outcome == ServerOutcome.Done && under == LiveUnder.Pinned) {
			ledger.clearBreak(instance, RelayBreak.RelayKeyChanged)
		}
		when (reply.outcome) {
			ServerOutcome.Done -> if (under != null) served(enrollment)?.let { found(it, reply, under) }
			ServerOutcome.Gone -> if (ledger.broken() == null && ledger.enrollment() == enrollment) return Upkeep.Gone
			ServerOutcome.CredentialRejected -> ledger.markBroken(RelayBreak.CredentialRejected, instance)
			ServerOutcome.Unverified -> return Upkeep.Unverified
			ServerOutcome.Outdated -> return Upkeep.Outdated
			is ServerOutcome.Retry -> return putOff(reply.outcome)
			else -> Unit
		}
		return Upkeep.Done
	}

	private fun found(target: RelayTarget, reply: ServerReply, under: LiveUnder) {
		when (reply.state) {
			RecordState.Ready, RecordState.Registering -> {
				under.broken?.let { return ledger.markBroken(it, target.instance, relayKeyHex = target.relayKey.hex) }
				val fcmToken = reply.fcmToken?.takeIf { reply.state == RecordState.Ready } ?: return
				when (under) {
					LiveUnder.Pinned -> ledger.adoptToken(target, fcmToken)
					LiveUnder.Candidate -> ledger.adoptToken(target, fcmToken, repinned = reply.keys?.relayKey)
					LiveUnder.OtherRelayKey, LiveUnder.OtherVapidKey -> Unit
				}
			}
			RecordState.Rejected -> ledger.markBroken(RelayBreak.RecordGone, target.instance)
			null -> Unit
		}
	}

	private fun served(enrollment: RelayEnrollment): RelayTarget? = ledger.target()?.takeIf { it.enrollment == enrollment }

	private fun paused(): Upkeep {
		ledger.pause()
		return Upkeep.Paused
	}

	private fun passedTheCheck(outcome: ServerOutcome): Boolean = when (outcome) {
		ServerOutcome.Done,
		ServerOutcome.Gone,
		ServerOutcome.CredentialRejected,
		ServerOutcome.DestinationRejected,
		ServerOutcome.DestinationFull,
		ServerOutcome.Exists,
		ServerOutcome.Refused,
		ServerOutcome.KeysChanged,
		-> true
		ServerOutcome.Unverified, ServerOutcome.Outdated, ServerOutcome.Paused, is ServerOutcome.Retry -> false
	}

	private fun putOff(outcome: ServerOutcome): Upkeep {
		val askedSeconds = (outcome as? ServerOutcome.Retry)?.afterMs?.let { it / MS_PER_SECOND } ?: 0L
		ledger.putOffCheck(maxOf(askedSeconds, CHECK_SPACING_SECONDS))
		return Upkeep.Retry
	}

	private fun settled(instance: String, next: RelayEnrollment, outcome: ServerOutcome): Upkeep {
		val replacement = when (outcome) {
			is ServerOutcome.Retry -> return putOff(outcome)
			ServerOutcome.Unverified -> return Upkeep.Unverified
			ServerOutcome.Outdated -> return Upkeep.Outdated
			ServerOutcome.Paused -> return paused()
			ServerOutcome.Gone -> return if (ledger.adoptEndpoint(instance, next)) Upkeep.Gone else Upkeep.Done
			ServerOutcome.CredentialRejected -> RelayBreak.CredentialRejected
			ServerOutcome.Done,
			ServerOutcome.DestinationRejected,
			ServerOutcome.DestinationFull,
			ServerOutcome.Exists,
			ServerOutcome.Refused,
			-> RelayBreak.Unregistered
			ServerOutcome.KeysChanged -> RelayBreak.RelayKeyChanged
		}
		ledger.replaceBreak(instance, from = RelayBreak.EndpointChanged, to = replacement)
		return Upkeep.Done
	}

	companion object {
		const val CHECK_INTERVAL_SECONDS = 15 * 60L
		const val CHECK_SPACING_SECONDS = 60L
		private const val MS_PER_SECOND = 1_000L
	}
}
