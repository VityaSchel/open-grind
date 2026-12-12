package org.opengrind.push.relay

import org.opengrind.push.MemoryPreferences
import org.opengrind.push.RelayCommitment

internal class PairingBench {
	val store = MemoryPreferences()
	var now = NOW
	val dropped = mutableListOf<Int>()
	val ledger = RelayLedger(store, nowSeconds = { now }, onTokensDropped = { dropped += it })
	val grindr = FakeGrindr()
	val registrar = RelayRegistrar(ledger, grindr, settled = { true })

	fun pair(
		instance: String,
		key: String = RelayFixtures.REFERENCE_PUBLIC,
		token: String = "id:t1",
		profileId: String = PROFILE,
		ts: Long = now,
	): String? = ledger.commit(
		RelayCommitment(
			server = RelayFixtures.SERVER,
			instance = instance,
			relayKeyHex = key,
			vapidKey = RelayFixtures.VAPID,
			profileId = profileId,
			fcmToken = token,
			enrollment = RelayFixtures.enrollment(to = "https://push.example.net/up/$instance"),
			resyncTs = ts,
		),
	)

	companion object {
		const val NOW = 1_793_000_000L
		const val DAY = 86_400L
		const val PROFILE = "1001"
		const val OTHER_PROFILE = "2002"
	}
}

internal class FakeGrindr : RelayTokenRegistry {
	var registerAnswer: (String) -> RelayAnswer = { RelayAnswer.Accepted }
	var unregisterAnswer: (String) -> RelayAnswer = { RelayAnswer.Accepted }
	val calls = mutableListOf<String>()

	override fun register(token: String, profileId: String): RelayAnswer {
		calls += "register $token $profileId"
		return registerAnswer(token)
	}

	override fun unregister(token: String, profileId: String): RelayAnswer {
		synchronized(calls) { calls += "unregister $token $profileId" }
		return unregisterAnswer(token)
	}
}
