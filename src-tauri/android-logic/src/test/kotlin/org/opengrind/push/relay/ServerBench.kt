package org.opengrind.push.relay

internal class FakeServer(override val attested: Boolean) : AttestablePushServer {
	val calls = mutableListOf<String>()
	var serverKeys = RelayFixtures.boots[0].keys()
	var keys: () -> ServerReply = { ServerReply(ServerOutcome.Done, ServerKeys(RelayFixtures.referenceKey, RelayFixtures.P256DH)) }
	var check: () -> ServerReply = { ServerReply(ServerOutcome.Done) }
	var enroll: () -> ServerReply = { ServerReply(ServerOutcome.Done) }
	var confirm: () -> ServerReply = { ready(TOKEN) }
	var lookup: () -> ServerReply = { ready(TOKEN) }
	var update: () -> ServerReply = { ServerReply(ServerOutcome.Done) }
	var unenroll: (RelayRecord) -> ServerReply = { ServerReply(ServerOutcome.Done) }

	override fun keys(): ServerReply = keys.invoke().also { calls += "keys" }

	override fun check(pinned: RelayKey): ServerReply = check.invoke().also { calls += "check" }

	override fun enroll(enrollment: RelayEnrollment): ServerReply = enroll.invoke().also { calls += "enroll ${enrollment.to}" }

	override fun confirm(enrollment: RelayEnrollment, code: String): ServerReply =
		confirm.invoke().also { calls += "confirm ${enrollment.to} $code" }

	override fun lookup(record: RelayRecord): ServerReply = lookup.invoke().answeredBy(this, serverKeys).also { calls += "lookup" }

	override fun update(current: RelayEnrollment, next: RelayEnrollment): ServerReply =
		update.invoke().answeredBy(this, serverKeys).also { calls += "update ${current.to} ${next.to}" }

	override fun unenroll(record: RelayRecord): ServerReply = unenroll.invoke(record).also { calls += "unenroll" }

	companion object {
		const val TOKEN = "fid:APA91bReady"

		fun ready(token: String) = ServerReply(ServerOutcome.Done, state = RecordState.Ready, fcmToken = token)

		fun registering() = ServerReply(ServerOutcome.Done, state = RecordState.Registering)

		fun retry(afterMs: Long? = null) = ServerReply(ServerOutcome.Retry(afterMs))

		fun failed(outcome: ServerOutcome) = ServerReply(outcome)

		fun sequence(vararg replies: ServerReply): () -> ServerReply {
			val queue = ArrayDeque(replies.toList())
			return { if (queue.size > 1) queue.removeFirst() else queue.first() }
		}
	}
}

internal class FakeWaits : EnrollmentWaits {
	var now = 0L
	val pauses = mutableListOf<Long>()
	var proof: RelayProof? = RelayProof(ts = 1_793_000_000L, code = RelayFixtures.PROOF_CODE)
	var cancelAfterPauses = Int.MAX_VALUE

	var signer: () -> RelayKey? = { null }

	override var cancelled = false

	override var proofKeys: Set<RelayKey> = emptySet()

	override fun nowMs(): Long = now

	override fun pause(ms: Long): Boolean {
		if (pauses.size >= cancelAfterPauses) cancelled = true
		if (cancelled) return false
		pauses += ms
		now += ms
		return true
	}

	override fun proof(timeoutMs: Long, skipping: Set<String>): RelayProof? {
		if (cancelled) return null
		val arrived = proof
			?.takeIf { signer()?.let { key -> key in proofKeys } ?: true }
			?.takeUnless { it.code in skipping }
		if (arrived == null) now += timeoutMs
		return arrived
	}
}

internal fun ServerReply.under(keys: ServerKeys?) = ServerReply(outcome, keys, state, fcmToken)

internal fun ServerReply.answeredBy(server: AttestablePushServer, serverKeys: ServerKeys): ServerReply = when (outcome) {
	ServerOutcome.Unverified, ServerOutcome.Outdated -> this
	else -> if (server.attested) under(keys ?: serverKeys) else this
}
