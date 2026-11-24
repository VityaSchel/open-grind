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
	private val alarms: RelayAlarmLog,
	private val nowSeconds: () -> Long,
) {
	fun fireOn(upkeep: Upkeep): Boolean {
		stop(upkeep.stop ?: return false)
		return true
	}

	fun fireOn(envelope: SignedEnvelope): Boolean {
		if (envelope.message() !is RelayAlarm) return false
		val pinned = ledger.relayKey() ?: return true
		val alarm = envelope.freshAlarm(pinned, nowSeconds()) ?: return true
		if (ledger.seenBefore(envelope.signatureHex())) return true
		alarms.record(alarm, received = nowSeconds())
		stop(RelayStop.Alarm)
		return true
	}

	private fun stop(stop: RelayStop) {
		val instance = ledger.instance() ?: return
		shutdown.cancelJobs()
		shutdown.unregisterDistributor(instance)
		if (ledger.forget(unenroll = false)) shutdown.scheduleOrphanCleanup()
		ledger.noteStop(stop)
		shutdown.leaveRelay()
		if (ledger.orphans() != null) shutdown.deleteOrphansPromptly()
	}
}

fun SignedEnvelope.freshAlarm(key: RelayKey, nowSeconds: Long): RelayAlarm? {
	val alarm = message() as? RelayAlarm ?: return null
	return alarm.takeIf { alarmIsFresh(it.ts, nowSeconds) && verifiedBy(key) }
}
