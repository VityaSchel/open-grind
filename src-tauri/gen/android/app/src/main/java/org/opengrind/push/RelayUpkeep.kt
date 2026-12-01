package org.opengrind.push

import android.content.Context
import android.util.Log
import java.util.concurrent.Executors
import org.opengrind.push.relay.RelayKillSwitch
import org.opengrind.push.relay.RelayShutdown
import org.opengrind.push.relay.Upkeep
import org.unifiedpush.android.connector.UnifiedPush

object RelayUpkeep {
	private const val TAG = "PushRelay"

	private val worker = Executors.newSingleThreadExecutor { task -> Thread(task, "opengrind-relay-upkeep") }

	private var flying: Flight? = null

	fun later(task: () -> Unit) = worker.execute { task() }

	fun opened(context: Context): Upkeep {
		if (!settled(context)) return Upkeep.Retry
		if (RelayPairing.ledger(context).checkPutOff()) return Upkeep.Done
		return maintain(context, forceCheck = false)
	}

	fun maintain(context: Context, forceCheck: Boolean): Upkeep {
		if (!settled(context)) return Upkeep.Retry
		val moved = moveEndpoint(context)
		val settled = moved.stop != null || moved == Upkeep.Gone
		val checked = if (settled) moved else RelayPairing.maintenance(context).check(forceCheck)
		if (killSwitch(context).fireOn(checked)) return checked
		RelayJobService.registerIfDue(context)
		if (checked == Upkeep.Gone) return checked
		return if (Upkeep.Retry in setOf(moved, checked)) Upkeep.Retry else Upkeep.Done
	}

	@Synchronized
	fun proofArrived(instance: String, content: ByteArray): Boolean {
		val flight = flying?.takeIf { it.instance == instance } ?: return false
		return flight.waits.proofArrived(content)
	}

	@Synchronized
	fun stop() {
		flying?.waits?.cancel()
	}

	@Synchronized
	fun yieldReenrollment() {
		flying?.takeIf { it.yields }?.waits?.cancel()
	}

	fun <T> fly(instance: String, waits: RelayWaits, yields: Boolean, run: () -> T): T {
		val flight = Flight(instance, waits, yields)
		synchronized(this) {
			flying?.waits?.cancel()
			flying = flight
		}
		try {
			return run()
		} finally {
			synchronized(this) { if (flying === flight) flying = null }
		}
	}

	private fun moveEndpoint(context: Context): Upkeep {
		val instance = RelayPairing.instance(context) ?: return Upkeep.Done
		val waits = RelayWaits().apply { proofKeys = setOfNotNull(RelayPairing.relayKey(context)) }
		return fly(instance, waits, yields = false) { RelayPairing.maintenance(context).moveEndpoint(waits) }
	}

	fun settled(context: Context): Boolean = runCatching { killSwitch(context).settled() }
		.onFailure { Log.e(TAG, "could not stop using the push server", it) }
		.getOrDefault(false)

	fun killSwitch(context: Context) = RelayKillSwitch(
		ledger = RelayPairing.ledger(context),
		shutdown = AndroidShutdown(context),
		alarms = RelayAlarms.log(context),
		nowSeconds = RelayPairing::nowSeconds,
		onUnfinished = { failure ->
			Log.e(TAG, "could not stop using the push server yet", failure)
			runCatching { RelayJobService.scheduleStopRetry(context) }
		},
	)

	private class AndroidShutdown(private val context: Context) : RelayShutdown {
		override fun abortSetup() = RelaySetup.abortForAlarm(context)

		override fun cancelJobs() {
			RelayJobService.cancel(context)
			RelayJobService.cancelUpkeep(context)
			stop()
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

	private class Flight(val instance: String, val waits: RelayWaits, val yields: Boolean)
}
