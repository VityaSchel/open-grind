package org.opengrind.push.relay

interface ReenrollSteps {
	fun schedule(delayMs: Long)

	fun cancel()

	fun register()

	fun cleanUpOrphans()
}

class ReenrollFlow(
	private val ledger: RelayLedger,
	private val plan: ReenrollPlan,
	private val steps: ReenrollSteps,
	private val killSwitch: RelayKillSwitch,
	private val attested: () -> Boolean,
	private val attempt: () -> Reenrollment,
) {
	fun woken() {
		ledger.beginReenroll()
		steps.schedule(plan.firstTryDelayMs())
	}

	fun opened(upkeep: Upkeep) {
		val waiting = plan.active()?.let(plan::firstTryPending) == true && attested()
		if (upkeep == Upkeep.Gone) recordGone(spread = false) else if (waiting) tryNow()
	}

	fun recordGone(spread: Boolean) {
		val run = plan.active()
		if (run == null) ledger.beginReenroll()
		when {
			!spread || !attested() -> tryNow()
			run == null -> steps.schedule(plan.firstTryDelayMs())
			plan.firstTryPending(run) -> Unit
			else -> tryNow()
		}
	}

	fun tryNow() {
		val run = plan.active() ?: return
		when (val result = attempt()) {
			Reenrollment.Enrolled -> {
				steps.register()
				end(run)
			}
			is Reenrollment.Later -> {
				if (result.adopted) steps.register()
				tryAgain(run, result.askedMs)
			}
			Reenrollment.Over -> end(run)
			is Reenrollment.Stopped -> killSwitch.fireOn(result.upkeep)
		}
		if (ledger.orphansPending()) steps.cleanUpOrphans()
	}

	private fun tryAgain(run: ReenrollRun, askedMs: Long?) {
		if (ledger.reenrollRun()?.number != run.number) return
		val delay = plan.retryDelayMs(run, askedMs) ?: return end(run)
		ledger.reenrollTried(run)
		steps.schedule(delay)
	}

	private fun end(run: ReenrollRun) {
		if (ledger.endReenroll(run)) steps.cancel()
	}
}
