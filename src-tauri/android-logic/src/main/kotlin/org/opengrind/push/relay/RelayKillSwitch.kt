package org.opengrind.push.relay

import org.opengrind.push.RelayStop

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
	private val alarms: RelayAlarmLog,
	private val nowSeconds: () -> Long,
) {
	fun fireOn(upkeep: Upkeep): Boolean {
		val stop = upkeep.stop ?: return false
		stop(stop, deleteAtGrindrNow = true)
		return true
	}

	fun fireOn(envelope: SignedEnvelope): Boolean {
		if (envelope.message() !is RelayAlarm) return false
		val pinned = ledger.relayKey() ?: return true
		val alarm = envelope.freshAlarm(pinned, nowSeconds()) ?: return true
		if (ledger.seenBefore(envelope.signatureHex())) return true
		alarms.record(alarm, received = nowSeconds())
		stop(RelayStop.Alarm, deleteAtGrindrNow = false)
		return true
	}

	private fun stop(stop: RelayStop, deleteAtGrindrNow: Boolean) {
		val instance = ledger.instance() ?: return
		shutdown.cancelJobs()
		if (deleteAtGrindrNow) registrar.unregisterAll()
		shutdown.unregisterDistributor(instance)
		if (ledger.forget(unenroll = false)) shutdown.scheduleOrphanCleanup()
		ledger.noteStop(stop)
		shutdown.leaveRelay()
	}
}

fun SignedEnvelope.freshAlarm(key: RelayKey, nowSeconds: Long): RelayAlarm? {
	val alarm = message() as? RelayAlarm ?: return null
	return alarm.takeIf { alarmIsFresh(it.ts, nowSeconds) && verifiedBy(key) }
}
