package org.opengrind.push

import android.content.Context
import java.util.concurrent.Executors
import org.opengrind.push.relay.RelayKillSwitch
import org.opengrind.push.relay.RelayShutdown
import org.opengrind.push.relay.Upkeep
import org.unifiedpush.android.connector.UnifiedPush

object RelayUpkeep {
	private val worker = Executors.newSingleThreadExecutor { task -> Thread(task, "opengrind-relay-upkeep") }

	private var moving: Move? = null

	fun later(task: () -> Unit) = worker.execute { task() }

	fun maintain(context: Context, forceCheck: Boolean): Upkeep {
		val moved = moveEndpoint(context)
		val checked = if (moved.stop != null) moved else RelayPairing.maintenance(context).check(forceCheck)
		if (killSwitch(context).fireOn(checked)) return checked
		RelayJobService.registerIfDue(context)
		return if (Upkeep.Retry in setOf(moved, checked)) Upkeep.Retry else Upkeep.Done
	}

	@Synchronized
	fun proofArrived(instance: String, content: ByteArray): Boolean {
		val move = moving?.takeIf { it.instance == instance } ?: return false
		return move.waits.proofArrived(content)
	}

	@Synchronized
	fun stop() {
		moving?.waits?.cancel()
	}

	private fun moveEndpoint(context: Context): Upkeep {
		val instance = RelayPairing.instance(context) ?: return Upkeep.Done
		val waits = RelayWaits().apply { relayKey = RelayPairing.relayKey(context) }
		val move = Move(instance, waits)
		synchronized(this) {
			moving?.waits?.cancel()
			moving = move
		}
		try {
			return RelayPairing.maintenance(context).moveEndpoint(waits)
		} finally {
			synchronized(this) { if (moving === move) moving = null }
		}
	}

	fun finishAlarm(context: Context) {
		runCatching { killSwitch(context).finishAlarm() }
	}

	fun killSwitch(context: Context) = RelayKillSwitch(
		ledger = RelayPairing.ledger(context),
		shutdown = AndroidShutdown(context),
		alarms = RelayAlarms.log(context),
		nowSeconds = RelayPairing::nowSeconds,
	)

	private class AndroidShutdown(private val context: Context) : RelayShutdown {
		override fun abortSetup() = RelaySetup.abortForAlarm(context)

		override fun cancelJobs() {
			RelayJobService.cancel(context)
			RelayJobService.cancelUpkeep(context)
		}

		override fun unregisterDistributor(instance: String) {
			runCatching { UnifiedPush.unregister(context, instance) }
		}

		override fun scheduleOrphanCleanup() = RelayJobService.scheduleOrphanCleanup(context, expedited = true)

		override fun leaveRelay() {
			if (PushSettings.dropFastSource(context, FastSource.Relay)) PushSchedule.follow(context, PushSettings.mode(context))
		}

		override fun deleteOrphansPromptly() =
			RelayRegistration.later { RelayRegistration.deleteOrphansPromptly(context) }
	}

	private class Move(val instance: String, val waits: RelayWaits)
}
