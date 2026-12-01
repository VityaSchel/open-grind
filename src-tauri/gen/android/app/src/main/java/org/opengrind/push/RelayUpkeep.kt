package org.opengrind.push

import android.content.Context
import android.util.Log
import java.util.concurrent.Executors
import org.opengrind.push.relay.RelayKillSwitch
import org.opengrind.push.relay.RelayLedger
import org.opengrind.push.relay.RelayShutdown
import org.opengrind.push.relay.Upkeep
import org.opengrind.push.relay.UpkeepRound
import org.opengrind.push.relay.UpkeepSteps
import org.unifiedpush.android.connector.UnifiedPush

object RelayUpkeep {
	private const val TAG = "PushRelay"

	private val worker = Executors.newSingleThreadExecutor { task -> Thread(task, "opengrind-relay-upkeep") }

	private var flying: Flight? = null

	fun later(task: () -> Unit) = worker.execute { task() }

	fun opened(context: Context): Upkeep = UpkeepRound(AndroidSteps(context)).opened()

	fun maintain(context: Context, forceCheck: Boolean): Upkeep = UpkeepRound(AndroidSteps(context)).run(forceCheck)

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
		val waits = RelayWaits()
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

	private class AndroidSteps(private val context: Context) : UpkeepSteps {
		override val ledger: RelayLedger
			get() = RelayPairing.ledger(context)

		override val killSwitch: RelayKillSwitch
			get() = killSwitch(context)

		override fun settled(): Boolean = settled(context)

		override fun moveEndpoint(): Upkeep = moveEndpoint(context)

		override fun check(force: Boolean): Upkeep = RelayPairing.maintenance(context).check(force)

		override fun registerIfDue() {
			RelayJobService.registerIfDue(context)
		}
	}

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
