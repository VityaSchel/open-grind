package org.opengrind.push.relay

import org.opengrind.push.RelayStop

interface RelayShutdown {
	fun cancelJobs()

	fun unregisterDistributor(instance: String)

	fun scheduleOrphanCleanup()

	fun leaveRelay()

	fun deleteOrphansPromptly()
}

class RelayKillSwitch(
	private val ledger: RelayLedger,
	private val shutdown: RelayShutdown,
	private val server: String,
	private val onUnfinished: (Exception) -> Unit = {},
) {
	fun fireOn(upkeep: Upkeep): Boolean {
		val stop = upkeep.stop ?: return false
		if (ledger.instance() == null) return true
		ledger.beginStop(stop)
		settled()
		return true
	}

	fun unfinished(): Boolean = ledger.unfinishedStop() != null

	fun settled(): Boolean {
		try {
			ledger.beginStopOnServerChange(server)
			finishStop()
		} catch (e: Exception) {
			onUnfinished(e)
		}
		return !unfinished()
	}

	private fun finishStop() {
		stop(ledger.unfinishedStop() ?: return)
		ledger.endStop()
	}

	private fun stop(stop: RelayStop) {
		ledger.instance()?.let { instance ->
			shutdown.unregisterDistributor(instance)
			ledger.forget(stop)
		}
		shutdown.cancelJobs()
		if (ledger.orphansPending()) shutdown.scheduleOrphanCleanup()
		shutdown.leaveRelay()
		if (ledger.orphans() != null) shutdown.deleteOrphansPromptly()
	}
}
