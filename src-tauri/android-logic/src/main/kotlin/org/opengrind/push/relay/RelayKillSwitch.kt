package org.opengrind.push.relay

import org.opengrind.push.RelayStop

interface RelayShutdown {
	fun abortSetup()

	fun cancelJobs()

	fun unregisterDistributor(instance: String)

	fun scheduleOrphanCleanup()

	fun leaveRelay()

	fun deleteOrphansPromptly()
}

class RelayKillSwitch(
	private val ledger: RelayLedger,
	private val shutdown: RelayShutdown,
	private val alarms: RelayAlarmLog,
	private val nowSeconds: () -> Long,
	private val onUnfinished: (Exception) -> Unit = {},
) {
	fun fireOn(upkeep: Upkeep): Boolean {
		val stop = upkeep.stop ?: return false
		if (ledger.instance() == null) return true
		ledger.beginStop(stop)
		settled()
		return true
	}

	fun fireOn(envelope: SignedEnvelope): Boolean {
		if (envelope.message() !is RelayAlarm) return false
		val pinned = ledger.relayKey() ?: return true
		val alarm = envelope.freshAlarm(pinned, nowSeconds()) ?: return true
		raise(alarm)
		return true
	}

	fun raise(alarm: RelayAlarm) {
		alarms.record(alarm, received = nowSeconds())
		settled()
	}

	fun unfinished(): Boolean = alarms.unsettled() || ledger.unfinishedStop() != null

	fun settled(): Boolean {
		try {
			finishAlarm()
			finishStop()
		} catch (e: Exception) {
			onUnfinished(e)
		}
		return !unfinished()
	}

	private fun finishAlarm() {
		if (!alarms.unsettled()) return
		ledger.barUnenrolls()
		shutdown.abortSetup()
		stop(RelayStop.Alarm)
		alarms.settle()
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

fun SignedEnvelope.freshAlarm(key: RelayKey, nowSeconds: Long): RelayAlarm? {
	val alarm = message() as? RelayAlarm ?: return null
	return alarm.takeIf { isFresh(it.ts, nowSeconds) && verifiedBy(key) }
}
