package org.opengrind.push

import android.content.Context
import java.util.concurrent.Executors
import org.opengrind.push.relay.Upkeep
import org.unifiedpush.android.connector.UnifiedPush

object RelayUpkeep {
	private val worker = Executors.newSingleThreadExecutor { task -> Thread(task, "opengrind-relay-upkeep") }

	private var moving: Move? = null

	fun later(task: () -> Unit) = worker.execute { task() }

	fun maintain(context: Context, forceCheck: Boolean): Upkeep {
		val moved = moveEndpoint(context)
		val checked = if (moved == Upkeep.Unverified) moved else RelayPairing.maintenance(context).check(forceCheck)
		if (checked == Upkeep.Unverified) {
			stopUnverified(context)
			return Upkeep.Unverified
		}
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

	private fun stopUnverified(context: Context) {
		val instance = RelayPairing.instance(context) ?: return
		RelayJobService.cancel(context)
		RelayJobService.cancelUpkeep(context)
		RelayRegistration.unregisterAll(context)
		runCatching { UnifiedPush.unregister(context, instance) }
		if (RelayPairing.forget(context, unenroll = false)) RelayJobService.scheduleOrphanCleanup(context)
		RelayPairing.noteUnverified(context)
		if (PushSettings.dropFastSource(context, FastSource.Relay)) PushSchedule.follow(context, PushSettings.mode(context))
	}

	private class Move(val instance: String, val waits: RelayWaits)
}
