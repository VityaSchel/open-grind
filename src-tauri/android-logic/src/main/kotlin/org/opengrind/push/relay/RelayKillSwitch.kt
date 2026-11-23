package org.opengrind.push.relay

interface RelayShutdown {
	fun cancelJobs()

	fun unregisterDistributor(instance: String)

	fun scheduleOrphanCleanup()

	fun leaveRelay()
}

class RelayKillSwitch(
	private val ledger: RelayLedger,
	private val registrar: RelayRegistrar,
	private val shutdown: RelayShutdown,
) {
	fun fireOn(upkeep: Upkeep): Boolean {
		val stop = upkeep.stop ?: return false
		val instance = ledger.instance() ?: return true
		shutdown.cancelJobs()
		registrar.unregisterAll()
		shutdown.unregisterDistributor(instance)
		if (ledger.forget(unenroll = false)) shutdown.scheduleOrphanCleanup()
		ledger.noteStop(stop)
		shutdown.leaveRelay()
		return true
	}
}
