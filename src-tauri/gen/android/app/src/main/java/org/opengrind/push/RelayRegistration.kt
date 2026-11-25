package org.opengrind.push

import android.content.Context
import android.os.SystemClock
import java.util.concurrent.Executors
import org.opengrind.push.relay.BoundedCalls
import org.opengrind.push.relay.RelayAnswer
import org.opengrind.push.relay.RelayRegistrar
import org.opengrind.push.relay.RelayTokenRegistry

object RelayRegistration {
	private const val ACCEPTED = 0
	private const val RETRYABLE = 1
	private const val ACCOUNT_CHANGED = 2

	private val worker = Executors.newSingleThreadExecutor { task -> Thread(task, "opengrind-relay") }

	private val waiters = Executors.newCachedThreadPool { task -> Thread(task, "opengrind-relay-prompt") }

	private val promptCalls = BoundedCalls(waiters)

	private val queuedCalls = BoundedCalls(worker)

	private val grindr = object : RelayTokenRegistry {
		override fun register(token: String, profileId: String) = answer { RelayGrindr.nativeRegister(token, profileId) }

		override fun unregister(token: String, profileId: String) =
			answer { RelayGrindr.nativeUnregister(token, profileId) }
	}

	fun later(task: () -> Unit) = worker.execute { task() }

	fun register(context: Context): RelayOutcome = registrar(context).register()

	fun registerPromptly(context: Context) {
		queuedCalls.within(RelayRegistrar.PROMPT_LIMIT_MS, registrar(context)::register)
	}

	fun unregisterAllPromptly(context: Context, answered: (RelayOutcome) -> Unit) {
		RelayPairing.ledger(context).retire()
		RelayUpkeep.yieldReenrollment()
		waiters.execute {
			val registrar = registrar(context)
			answered(queuedCalls.within(RelayRegistrar.PROMPT_LIMIT_MS, registrar::unregisterAll) ?: RelayOutcome.Failed)
		}
	}

	fun deleteOrphans(context: Context): RelayOutcome = registrar(context).deleteOrphans()

	fun deleteOrphansPromptly(context: Context): RelayOutcome =
		registrar(context).deleteOrphansPromptly(promptCalls, SystemClock::elapsedRealtime)

	private fun registrar(context: Context) =
		RelayRegistrar(RelayPairing.ledger(context), grindr, settled = { RelayUpkeep.settled(context) })

	private fun answer(call: () -> Int): RelayAnswer =
		when (runCatching(call).getOrDefault(RETRYABLE)) {
			ACCEPTED -> RelayAnswer.Accepted
			ACCOUNT_CHANGED -> RelayAnswer.AccountChanged
			else -> RelayAnswer.Retryable
		}
}
