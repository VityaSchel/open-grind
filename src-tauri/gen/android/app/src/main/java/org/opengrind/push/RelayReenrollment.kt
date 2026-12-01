package org.opengrind.push

import android.content.Context
import kotlin.random.Random
import org.opengrind.push.relay.ReenrollFlow
import org.opengrind.push.relay.ReenrollPlan
import org.opengrind.push.relay.ReenrollSteps
import org.opengrind.push.relay.ReenrollWake
import org.opengrind.push.relay.Reenrollment
import org.opengrind.push.relay.RelayReenroller
import org.opengrind.push.relay.SignedEnvelope
import org.opengrind.push.relay.Upkeep

object RelayReenrollment {
	fun takes(context: Context, envelope: SignedEnvelope): Boolean = ReenrollWake(
		ledger = RelayPairing.ledger(context),
		alarms = RelayAlarms.log(context),
		flow = flow(context),
		nowSeconds = RelayPairing::nowSeconds,
	).takes(envelope)

	fun opened(context: Context, upkeep: Upkeep) = flow(context).opened(upkeep)

	fun recordGone(context: Context, spread: Boolean) = flow(context).recordGone(spread)

	fun tryNow(context: Context) = flow(context).tryNow()

	private fun flow(context: Context): ReenrollFlow {
		val ledger = RelayPairing.ledger(context)
		val plan = ReenrollPlan(ledger, RelayPairing::nowSeconds, Random.Default::nextDouble)
		return ReenrollFlow(
			ledger,
			plan,
			AndroidSteps(context),
			attested = { PushServer.calls(context).attested },
		) { attempt(context) }
	}

	private fun attempt(context: Context): Reenrollment {
		val instance = RelayPairing.instance(context) ?: return Reenrollment.Over
		val waits = RelayWaits().apply { proofKeys = setOfNotNull(RelayPairing.relayKey(context)) }
		val reenroller = RelayReenroller(
			ledger = RelayPairing.ledger(context),
			alarms = RelayAlarms.log(context),
			server = PushServer.calls(context),
			waits = waits,
			setupInProgress = RelaySetup::inProgress,
			settled = { RelayUpkeep.settled(context) },
		)
		return RelayUpkeep.fly(instance, waits, yields = true, run = reenroller::attempt)
	}

	private class AndroidSteps(private val context: Context) : ReenrollSteps {
		override fun schedule(delayMs: Long) = RelayJobService.scheduleReenrollment(context, delayMs)

		override fun cancel() = RelayJobService.cancelReenrollment(context)

		override fun register() {
			if (RelayJobService.registerIfDue(context)) RelayRegistration.registerPromptly(context)
		}

		override fun cleanUpOrphans() = RelayJobService.scheduleOrphanCleanup(context)

		override fun stop(upkeep: Upkeep) {
			RelayUpkeep.killSwitch(context).fireOn(upkeep)
		}
	}
}
