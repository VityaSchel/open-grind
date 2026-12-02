package org.opengrind.push.relay

class StopGate(
	private val server: AttestablePushServer,
	private val killSwitch: RelayKillSwitch,
) : AttestablePushServer {
	override val attested: Boolean
		get() = server.attested

	override fun keys(): ServerReply = unlessStopping { server.keys() }

	override fun check(pinned: RelayKey): ServerReply = unlessStopping { server.check(pinned) }

	override fun enroll(enrollment: RelayEnrollment): ServerReply = unlessStopping { server.enroll(enrollment) }

	override fun confirm(enrollment: RelayEnrollment, code: String): ServerReply =
		unlessStopping { server.confirm(enrollment, code) }

	override fun lookup(record: RelayRecord): ServerReply = unlessStopping { server.lookup(record) }

	override fun update(current: RelayEnrollment, next: RelayEnrollment): ServerReply =
		unlessStopping { server.update(current, next) }

	override fun unenroll(record: RelayRecord): ServerReply = unlessStopping { server.unenroll(record) }

	private fun unlessStopping(call: () -> ServerReply): ServerReply {
		if (!killSwitch.unfinished()) return call()
		killSwitch.settled()
		return ServerReply(ServerOutcome.Retry(afterMs = null))
	}
}
