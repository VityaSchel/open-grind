package org.opengrind.push.relay

import org.opengrind.push.RelayBreak
import org.opengrind.push.RelayOutcome

enum class RelayAnswer {
	Accepted,
	Retryable,
	AccountChanged,
}

interface RelayTokenRegistry {
	fun register(token: String, profileId: String): RelayAnswer

	fun unregister(token: String, profileId: String): RelayAnswer
}

class RelayRegistrar(
	private val ledger: RelayLedger,
	private val registry: RelayTokenRegistry,
	private val settled: () -> Boolean,
) {
	fun register(): RelayOutcome {
		if (ledger.retiring()) return RelayOutcome.Done
		if (!settled()) return RelayOutcome.Failed
		deleteOrphans()
		val instance = ledger.instance() ?: return RelayOutcome.Unpaired
		if (!ledger.paired() || ledger.broken() != null) return RelayOutcome.Unpaired
		val profileId = ledger.profileId() ?: return RelayOutcome.Unpaired
		if (ledger.paused()) return deleteEach(instance = instance, profileId = profileId, tokens = ledger.everyToken())
		val token = ledger.fcmToken() ?: return RelayOutcome.Done
		ledger.registrationStarting(token)
		return when (registry.register(token, profileId)) {
			RelayAnswer.Accepted -> {
				ledger.recordRegistered(token, ofProfile = profileId)
				val retired = ledger.pendingDelete(ofProfile = profileId)
				val deletion = deleteEach(instance = instance, profileId = profileId, tokens = retired)
				if (deletion == RelayOutcome.AccountChanged) deletion else RelayOutcome.Done
			}
			RelayAnswer.AccountChanged -> accountChanged(instance = instance, profileId = profileId)
			RelayAnswer.Retryable -> RelayOutcome.Failed
		}
	}

	fun unregisterAll(): RelayOutcome {
		val orphanDeletion = deleteOrphans()
		val instance = ledger.instance() ?: return orphanDeletion
		val profileId = ledger.profileId() ?: return orphanDeletion
		val pairedDeletion = deleteEach(instance = instance, profileId = profileId, tokens = ledger.everyToken())
		return if (pairedDeletion == RelayOutcome.Done) orphanDeletion else pairedDeletion
	}

	fun deleteOrphans(): RelayOutcome = deleteOrphansBy { token, profileId -> registry.unregister(token, profileId) }

	fun deleteOrphansPromptly(calls: BoundedCalls, nowMs: () -> Long): RelayOutcome {
		val countdown = Countdown(PROMPT_LIMIT_MS, nowMs)
		return deleteOrphansBy { token, profileId ->
			val leftMs = countdown.leftMs()
			if (leftMs == 0L) return RelayOutcome.Failed
			calls.within(leftMs) { registry.unregister(token, profileId) } ?: RelayAnswer.Retryable
		}
	}

	private inline fun deleteOrphansBy(unregister: (token: String, profileId: String) -> RelayAnswer): RelayOutcome {
		val orphans = ledger.orphans() ?: return RelayOutcome.Done
		var undeleted = false
		for (token in orphans.tokens) {
			if (!ledger.orphaned(token, orphans.profileId)) continue
			when (unregister(token, orphans.profileId)) {
				RelayAnswer.Accepted -> ledger.orphanDeleted(token, orphans.profileId)
				RelayAnswer.AccountChanged -> {
					ledger.dropOrphans(ofProfile = orphans.profileId)
					return RelayOutcome.Done
				}
				RelayAnswer.Retryable -> undeleted = true
			}
		}
		return if (undeleted) RelayOutcome.Failed else RelayOutcome.Done
	}

	private fun deleteEach(instance: String, profileId: String, tokens: Set<String>): RelayOutcome {
		var undeleted = false
		for (token in tokens) {
			when (registry.unregister(token, profileId)) {
				RelayAnswer.Accepted -> ledger.recordDeleted(token, ofProfile = profileId)
				RelayAnswer.AccountChanged -> return accountChanged(instance = instance, profileId = profileId)
				RelayAnswer.Retryable -> undeleted = true
			}
		}
		return if (undeleted) RelayOutcome.Failed else RelayOutcome.Done
	}

	private fun accountChanged(instance: String, profileId: String): RelayOutcome {
		ledger.markBroken(RelayBreak.AccountChanged, instance, ofProfile = profileId)
		return RelayOutcome.AccountChanged
	}

	companion object {
		const val PROMPT_LIMIT_MS = 20_000L
	}
}
