package org.opengrind.push

import android.content.Context
import java.util.concurrent.Executors
import org.opengrind.push.relay.Upkeep

object RelayUpkeep {
	private val worker = Executors.newSingleThreadExecutor { task -> Thread(task, "opengrind-relay-upkeep") }

	private var moving: Move? = null

	fun later(task: () -> Unit) = worker.execute { task() }

	fun moveEndpoint(context: Context): Upkeep {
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

	@Synchronized
	fun proofArrived(instance: String, content: ByteArray): Boolean {
		val move = moving?.takeIf { it.instance == instance } ?: return false
		return move.waits.proofArrived(content)
	}

	@Synchronized
	fun stop() {
		moving?.waits?.cancel()
	}

	private class Move(val instance: String, val waits: RelayWaits)
}
