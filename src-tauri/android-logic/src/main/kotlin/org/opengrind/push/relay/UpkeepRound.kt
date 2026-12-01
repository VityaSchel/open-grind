package org.opengrind.push.relay

interface UpkeepSteps {
	val ledger: RelayLedger

	val killSwitch: RelayKillSwitch

	fun settled(): Boolean

	fun moveEndpoint(): Upkeep

	fun check(force: Boolean): Upkeep

	fun registerIfDue()
}

class UpkeepRound(private val steps: UpkeepSteps) {
	fun opened(): Upkeep {
		if (!steps.settled()) return Upkeep.Retry
		if (steps.ledger.checkPutOff()) return Upkeep.Done
		return run(forceCheck = false)
	}

	fun run(forceCheck: Boolean): Upkeep {
		if (!steps.settled()) return Upkeep.Retry
		val moved = steps.moveEndpoint()
		val checked = if (moved.stop != null || moved == Upkeep.Gone) moved else steps.check(forceCheck)
		if (steps.killSwitch.fireOn(checked)) return checked
		steps.registerIfDue()
		if (checked == Upkeep.Gone) return checked
		return if (Upkeep.Retry in setOf(moved, checked)) Upkeep.Retry else Upkeep.Done
	}
}
