package org.opengrind.push.relay

import org.opengrind.push.RelayBreak
import org.opengrind.push.RelayOutcome

enum class Upkeep {
	Done,
	Retry,
	Unverified,
}

class RelayMaintenance(private val ledger: RelayLedger, private val server: PushServerCalls) {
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
			is Enrolled.Failed -> settled(instance, moved.outcome)
			Enrolled.ProofMissing, is Enrolled.Cancelled -> Upkeep.Retry
		}
	}

	fun unenrollOrphans(): RelayOutcome {
		var retry = false
		for (record in ledger.orphanedRecords()) {
			when (server.unenroll(record).outcome) {
				is ServerOutcome.Retry -> retry = true
				ServerOutcome.Unverified -> Unit
				else -> ledger.recordUnenrolled(record)
			}
		}
		return if (retry) RelayOutcome.Failed else RelayOutcome.Done
	}

	private fun settled(instance: String, outcome: ServerOutcome): Upkeep {
		val replacement = when (outcome) {
			is ServerOutcome.Retry -> return Upkeep.Retry
			ServerOutcome.Unverified -> return Upkeep.Unverified
			ServerOutcome.Gone -> RelayBreak.RecordGone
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
}
