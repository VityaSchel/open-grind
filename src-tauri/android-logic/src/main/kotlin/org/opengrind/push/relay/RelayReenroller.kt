package org.opengrind.push.relay

import org.opengrind.push.RelayBreak

sealed interface Reenrollment {
	data object Enrolled : Reenrollment

	data class Later(val askedMs: Long?, val adopted: Boolean = false) : Reenrollment

	data object Over : Reenrollment

	data class Stopped(val upkeep: Upkeep) : Reenrollment
}

class RelayReenroller(
	private val ledger: RelayLedger,
	private val alarms: RelayAlarmLog,
	private val server: AttestablePushServer,
	private val waits: EnrollmentWaits,
	private val setupInProgress: () -> Boolean,
	private val settled: () -> Boolean = { !alarms.unsettled() },
) {
	fun attempt(): Reenrollment {
		if (!settled()) return Reenrollment.Later(askedMs = null)
		val target = ledger.target() ?: return unserved()
		val calls = WantedCalls(server) { wanted(target) }
		val reply = calls.lookup(target.enrollment.record)
		return when (reply.outcome) {
			ServerOutcome.Done -> found(target, reply)
			ServerOutcome.Gone -> enroll(target, calls)
			ServerOutcome.CredentialRejected -> broken(target, RelayBreak.CredentialRejected)
			else -> notYet(reply.outcome)
		}
	}

	private fun found(target: RelayTarget, reply: ServerReply): Reenrollment = when (reply.state) {
		RecordState.Ready -> reply.fcmToken
			?.takeIf { it != ledger.fcmToken() }
			?.let { adopt(target, it) }
			?: Reenrollment.Later(askedMs = null)
		RecordState.Registering, null -> Reenrollment.Later(askedMs = null)
		RecordState.Rejected -> broken(target, RelayBreak.RecordGone)
	}

	private fun enroll(target: RelayTarget, calls: PushServerCalls): Reenrollment {
		val keys = calls.check(target.relayKey).outcome
		if (keys == ServerOutcome.KeysChanged) return broken(target, RelayBreak.RelayKeyChanged)
		if (keys != ServerOutcome.Done) return notYet(keys)
		val enrolled = RelayEnroller(calls, waits, sendWindowMs = 0L).enroll(target.enrollment)
		val outcome = when (enrolled) {
			is Enrolled.Ready -> enrolled.fcmToken
				?.let { commit(target, it, enrolled.proofTs) }
				?: Reenrollment.Later(askedMs = null)
			is Enrolled.Failed -> notYet(enrolled.outcome)
			Enrolled.ProofMissing, is Enrolled.Cancelled -> Reenrollment.Later(askedMs = null)
		}
		ledger.abandon(target)
		return outcome
	}

	private fun commit(target: RelayTarget, fcmToken: String, proofTs: Long?): Reenrollment {
		if (!wanted(target) || !ledger.reenrolled(target, fcmToken, proofTs)) return unserved()
		return Reenrollment.Enrolled
	}

	private fun adopt(target: RelayTarget, fcmToken: String): Reenrollment {
		val committed = commit(target, fcmToken, proofTs = null)
		return if (committed == Reenrollment.Enrolled) Reenrollment.Later(askedMs = null, adopted = true) else committed
	}

	private fun broken(target: RelayTarget, reason: RelayBreak): Reenrollment {
		if (ledger.serves(target)) ledger.markBroken(reason, target.instance, ofProfile = target.profileId)
		return Reenrollment.Over
	}

	private fun unserved(): Reenrollment = when {
		ledger.instance() == null || ledger.retiring() || ledger.unfinishedStop() != null -> Reenrollment.Over
		ledger.broken() == null || ledger.broken() == RelayBreak.EndpointChanged -> Reenrollment.Later(askedMs = null)
		else -> Reenrollment.Over
	}

	private fun notYet(outcome: ServerOutcome): Reenrollment = when (outcome) {
		ServerOutcome.Unverified -> Reenrollment.Stopped(Upkeep.Unverified)
		ServerOutcome.Outdated -> Reenrollment.Stopped(Upkeep.Outdated)
		is ServerOutcome.Retry -> Reenrollment.Later(outcome.afterMs)
		ServerOutcome.Done,
		ServerOutcome.Gone,
		ServerOutcome.CredentialRejected,
		ServerOutcome.DestinationRejected,
		ServerOutcome.DestinationFull,
		ServerOutcome.Exists,
		ServerOutcome.Refused,
		ServerOutcome.KeysChanged,
		-> Reenrollment.Later(askedMs = null)
	}

	private fun wanted(target: RelayTarget): Boolean =
		!waits.cancelled && !setupInProgress() && !alarms.unsettled() && ledger.serves(target)
}

private class WantedCalls(private val server: PushServerCalls, private val wanted: () -> Boolean) : PushServerCalls {
	override fun keys(): ServerReply = ifWanted { server.keys() }

	override fun check(pinned: RelayKey): ServerReply = ifWanted { server.check(pinned) }

	override fun enroll(enrollment: RelayEnrollment): ServerReply = ifWanted { server.enroll(enrollment) }

	override fun confirm(enrollment: RelayEnrollment, code: String): ServerReply =
		ifWanted { server.confirm(enrollment, code) }

	override fun lookup(record: RelayRecord): ServerReply = ifWanted { server.lookup(record) }

	override fun update(current: RelayEnrollment, next: RelayEnrollment): ServerReply =
		ifWanted { server.update(current, next) }

	override fun unenroll(record: RelayRecord): ServerReply = ifWanted { server.unenroll(record) }

	private fun ifWanted(call: () -> ServerReply): ServerReply =
		if (wanted()) call() else ServerReply(ServerOutcome.Refused)
}
