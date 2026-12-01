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
		val keys = reply.answeredUnder.takeIf { server.attested }
		val gone = reply.outcome == ServerOutcome.Gone
		if (keys != null && ledger.vapidKeyDiffers(target.instance, keys, gone)) return unserved()
		return when (reply.outcome) {
			ServerOutcome.Done -> found(target, reply)
			ServerOutcome.Gone -> lost(target, reply, calls)
			ServerOutcome.CredentialRejected -> broken(target, RelayBreak.CredentialRejected)
			else -> notYet(reply.outcome)
		}
	}

	private fun found(target: RelayTarget, reply: ServerReply): Reenrollment = when (reply.state) {
		RecordState.Ready -> live(target, reply, reply.fcmToken)
		RecordState.Registering -> live(target, reply, fcmToken = null)
		RecordState.Rejected -> broken(target, RelayBreak.RecordGone)
		null -> Reenrollment.Later(askedMs = null)
	}

	private fun live(target: RelayTarget, reply: ServerReply, fcmToken: String?): Reenrollment {
		val under = if (server.attested) reply.keys?.let(ledger::liveUnder) else LiveUnder.Pinned
		under?.broken?.let { return broken(target, it) }
		if (fcmToken == null) return Reenrollment.Later(askedMs = null)
		return when (under) {
			LiveUnder.Candidate -> commit(target, fcmToken, proofTs = null, repinned = reply.keys?.relayKey)
			LiveUnder.Pinned -> if (fcmToken == ledger.fcmToken()) Reenrollment.Later(askedMs = null) else adopt(target, fcmToken)
			LiveUnder.OtherRelayKey, LiveUnder.OtherVapidKey, null -> Reenrollment.Later(askedMs = null)
		}
	}

	private fun lost(target: RelayTarget, reply: ServerReply, calls: PushServerCalls): Reenrollment {
		if (!server.attested) return lostByPinned(target, calls)
		val candidate = reply.keys ?: return Reenrollment.Later(askedMs = null)
		ledger.dropCandidate(target, unless = candidate.relayKey)
		return enroll(target, calls, candidate)
	}

	private fun lostByPinned(target: RelayTarget, calls: PushServerCalls): Reenrollment {
		val keys = calls.check(target.relayKey).outcome
		if (keys == ServerOutcome.KeysChanged) return broken(target, RelayBreak.RelayKeyChanged)
		if (keys != ServerOutcome.Done) return notYet(keys)
		return enroll(target, calls, candidate = null)
	}

	private fun enroll(target: RelayTarget, calls: PushServerCalls, candidate: ServerKeys?): Reenrollment {
		waits.proofKeys = setOf(candidate?.relayKey ?: target.relayKey)
		val enroller = RelayEnroller(calls, waits, sendWindowMs = 0L) {
			candidate == null || ledger.nominate(target, candidate.relayKey)
		}
		val outcome = when (val enrolled = enroller.enroll(target.enrollment)) {
			is Enrolled.Ready -> enrolled.fcmToken
				?.let { commit(target, it, enrolled.proofTs, repinned = candidate?.relayKey) }
				?: Reenrollment.Later(askedMs = null)
			is Enrolled.Failed -> notYet(enrolled.outcome)
			Enrolled.ProofMissing, is Enrolled.Cancelled -> Reenrollment.Later(askedMs = null)
		}
		ledger.abandon(target)
		return outcome
	}

	private fun commit(target: RelayTarget, fcmToken: String, proofTs: Long?, repinned: RelayKey? = null): Reenrollment {
		if (!wanted(target) || !ledger.reenrolled(target, fcmToken, proofTs, repinned)) return unserved()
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
