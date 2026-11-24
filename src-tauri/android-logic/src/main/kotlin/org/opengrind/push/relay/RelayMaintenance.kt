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
}

class RelayMaintenance(
	private val ledger: RelayLedger,
	private val server: PushServerCalls,
	private val alarms: RelayAlarmLog,
) {
	fun moveEndpoint(waits: EnrollmentWaits): Upkeep {
		if (ledger.broken() != RelayBreak.EndpointChanged) return Upkeep.Done
		val instance = ledger.instance() ?: return Upkeep.Done
		val current = ledger.enrollment()
		val next = ledger.nextEnrollment()
		if (current == null || next == null) {
			ledger.replaceBreak(instance, from = RelayBreak.EndpointChanged, to = RelayBreak.Unregistered)
			return Upkeep.Done
		}
		return when (val moved = RelayEnroller(server, waits).move(current, next)) {
			is Enrolled.Ready -> {
				ledger.endpointMoved(instance, next, moved.fcmToken)
				Upkeep.Done
			}
			is Enrolled.Failed -> settled(instance, next, moved.outcome)
			Enrolled.ProofMissing, is Enrolled.Cancelled -> Upkeep.Retry
		}
	}

	fun check(force: Boolean): Upkeep {
		val instance = ledger.instance() ?: return Upkeep.Done
		val pinned = ledger.relayKey() ?: return Upkeep.Done
		if (!force && !ledger.checkDue(CHECK_INTERVAL_SECONDS)) return Upkeep.Done
		when (server.check(pinned).outcome) {
			ServerOutcome.Done -> ledger.clearBreak(instance, RelayBreak.RelayKeyChanged)
			ServerOutcome.KeysChanged -> ledger.markBroken(RelayBreak.RelayKeyChanged, instance)
			ServerOutcome.Unverified -> return Upkeep.Unverified
			ServerOutcome.Outdated -> return Upkeep.Outdated
			else -> return Upkeep.Retry
		}
		ledger.recordChecked()
		return lookedUp(instance)
	}

	fun unenrollOrphans(): RelayOutcome {
		var retry = false
		for (record in ledger.orphanedRecords()) {
			if (alarms.unsettled() || record !in ledger.orphanedRecords()) continue
			when (server.unenroll(record).outcome) {
				is ServerOutcome.Retry -> retry = true
				ServerOutcome.Unverified, ServerOutcome.Outdated -> Unit
				else -> ledger.recordUnenrolled(record)
			}
		}
		return if (retry) RelayOutcome.Failed else RelayOutcome.Done
	}

	private fun lookedUp(instance: String): Upkeep {
		if (ledger.broken() != null) return Upkeep.Done
		val enrollment = ledger.enrollment() ?: return Upkeep.Done
		val reply = server.lookup(enrollment.record)
		when (reply.outcome) {
			ServerOutcome.Done -> when (reply.state) {
				RecordState.Ready -> reply.fcmToken?.let { ledger.adoptToken(instance, it) }
				RecordState.Rejected -> ledger.markBroken(RelayBreak.RecordGone, instance)
				RecordState.Registering, null -> Unit
			}
			ServerOutcome.Gone -> return if (ledger.enrollment() == enrollment) Upkeep.Gone else Upkeep.Done
			ServerOutcome.CredentialRejected -> ledger.markBroken(RelayBreak.CredentialRejected, instance)
			ServerOutcome.Unverified -> return Upkeep.Unverified
			ServerOutcome.Outdated -> return Upkeep.Outdated
			else -> Unit
		}
		return Upkeep.Done
	}

	private fun settled(instance: String, next: RelayEnrollment, outcome: ServerOutcome): Upkeep {
		val replacement = when (outcome) {
			is ServerOutcome.Retry -> return Upkeep.Retry
			ServerOutcome.Unverified -> return Upkeep.Unverified
			ServerOutcome.Outdated -> return Upkeep.Outdated
			ServerOutcome.Gone -> return if (ledger.adoptEndpoint(instance, next)) Upkeep.Gone else Upkeep.Done
			ServerOutcome.CredentialRejected -> RelayBreak.CredentialRejected
			ServerOutcome.Done,
			ServerOutcome.DestinationRejected,
			ServerOutcome.DestinationFull,
			ServerOutcome.Exists,
			ServerOutcome.Refused,
			ServerOutcome.KeysChanged,
			-> RelayBreak.Unregistered
		}
		ledger.replaceBreak(instance, from = RelayBreak.EndpointChanged, to = replacement)
		return Upkeep.Done
	}

	companion object {
		const val CHECK_INTERVAL_SECONDS = 6 * 60 * 60L
	}
}
