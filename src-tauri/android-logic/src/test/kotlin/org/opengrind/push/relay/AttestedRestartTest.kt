package org.opengrind.push.relay

import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.opengrind.push.RelayBreak
import org.opengrind.push.relay.FakeServer.Companion.failed
import org.opengrind.push.relay.FakeServer.Companion.ready
import org.opengrind.push.relay.FakeServer.Companion.registering
import org.opengrind.push.relay.FakeServer.Companion.retry
import org.opengrind.push.relay.PairingBench.Companion.DAY
import org.opengrind.push.relay.PairingBench.Companion.PROFILE
import org.opengrind.push.relay.ReenrollDevice.Companion.OLD
import org.opengrind.push.relay.RelayFixtures.OTHER_VAPID
import org.opengrind.push.relay.RelayFixtures.boots

class AttestedRestartTest {
	private val device = ReenrollDevice(attested = true)
	private val server = device.server
	private val record = RelayFixtures.enrollment().record
	private val pinnedWithToken = linkedSetOf<Pair<String?, String?>>()

	init {
		notePin()
		device.pairing.onWrite = ::notePin
	}

	private fun notePin() {
		pinnedWithToken += device.pairing.string("relay_key") to device.pairing.string("fcm_token")
	}

	private fun process() = ReenrollProcess(device)

	private val ledger: RelayLedger
		get() = process().ledger

	private fun restart(boot: Int, vapidKey: String = RelayFixtures.VAPID) = server.restart(boots[boot].keys(vapidKey))

	private fun onceAfter(call: String, then: () -> Unit) {
		server.afterCall = {
			if (it == call) {
				server.afterCall = {}
				then()
			}
		}
	}

	private fun assertPaired(boot: Int, token: String, candidate: Int? = null) {
		assertEquals(boots[boot].relayKey, ledger.relayKey())
		assertEquals(candidate?.let { boots[it].relayKey }, ledger.candidate())
		assertEquals(token, ledger.fcmToken())
		assertNull(ledger.broken())
		assertEquals(mapOf(token to PROFILE), device.grindr.live)
	}

	private fun assertBroken(reason: RelayBreak) {
		assertEquals(reason, ledger.broken())
		assertEquals(boots[0].relayKey, ledger.relayKey())
		assertEquals(OLD, ledger.fcmToken())
	}

	@After
	fun `no token was ever stored with another boot's pin`() {
		val bootOf = mapOf(OLD to boots[0].relayKey, "id:rotated" to boots[0].relayKey) + server.issuedUnder
		for ((key, token) in pinnedWithToken) {
			if (key != null) assertEquals("$token", bootOf.getValue(token!!).hex, key)
		}
	}

	@Test
	fun `a restart with a new relay key is re-enrolled and pinned to the new key`() {
		restart(1)
		process().hourlyCheck()
		assertPaired(boot = 0, token = OLD)
		process().jobRuns()
		assertPaired(boot = 1, token = "id:new1")
		assertEquals(listOf("lookup", "lookup", "enroll", "confirm"), server.calls)
		assertEquals(setOf("id:new1"), ledger.registered())
		assertNull(ledger.reenrollRun())
		assertNull(device.scheduledMs)
	}

	@Test
	fun `restarts one after another are each followed`() {
		for (boot in listOf(1, 2, 1, 0)) {
			restart(boot)
			process().reenrolls()
			assertEquals(boots[boot].relayKey, ledger.relayKey())
			assertEquals(server.records[record], ledger.fcmToken())
		}
	}

	private fun googleIsSlowAfterARestart() {
		restart(1)
		server.googleIsSlow = true
		process().reenrolls()
		assertPaired(boot = 0, token = OLD, candidate = 1)
	}

	@Test
	fun `a slow token is adopted with its key by the next try`() {
		googleIsSlowAfterARestart()
		process().jobRuns()
		assertPaired(boot = 0, token = OLD, candidate = 1)
		server.googleAnswers()
		process().jobRuns()
		assertPaired(boot = 1, token = "id:new1")
		assertNull(ledger.reenrollRun())
		assertNull(device.scheduledMs)
	}

	@Test
	fun `a slow token is adopted with its key by the hourly check once the run is over`() {
		googleIsSlowAfterARestart()
		while (device.scheduledMs != null) process().jobRuns()
		assertPaired(boot = 0, token = OLD, candidate = 1)
		process().hourlyCheck()
		assertPaired(boot = 0, token = OLD, candidate = 1)
		server.googleAnswers()
		server.calls.clear()
		process().hourlyCheck()
		assertEquals(listOf("lookup"), server.calls)
		assertPaired(boot = 1, token = "id:new1")
	}

	@Test
	fun `a slow token that comes up while polling is committed with its key`() {
		restart(1)
		server.googleIsSlow = true
		var lookups = 0
		server.onCall = { if (it == "lookup" && ++lookups == 4) server.googleAnswers() }
		process().reenrolls()
		assertPaired(boot = 1, token = "id:new1")
	}

	@Test
	fun `a token that happens to be the old one still pins the key it lives under`() {
		googleIsSlowAfterARestart()
		server.records[record] = OLD
		server.googleAnswers()
		process().hourlyCheck()
		assertPaired(boot = 1, token = OLD)
		pinnedWithToken.clear()
	}

	private fun killedAfter(call: String) {
		onceAfter(call) { throw Killed() }
		try {
			process().reenrolls()
		} catch (e: Killed) {
			device.worker.clear()
			return
		}
		throw AssertionError("$call was never made")
	}

	@Test
	fun `a crash between confirm and commit is finished by the hourly check`() {
		restart(1)
		killedAfter("confirm")
		assertPaired(boot = 0, token = OLD, candidate = 1)
		server.calls.clear()
		process().hourlyCheck()
		assertEquals(listOf("lookup"), server.calls)
		assertPaired(boot = 1, token = "id:new1")
	}

	@Test
	fun `a crash between confirm and commit is finished by the next try`() {
		restart(1)
		killedAfter("confirm")
		ledger.beginReenroll()
		server.calls.clear()
		val process = process()
		process.flow.tryNow()
		device.drain()
		assertEquals(listOf("lookup"), server.calls)
		assertPaired(boot = 1, token = "id:new1")
	}

	@Test
	fun `a confirm whose answer is lost is finished by the next try`() {
		restart(1)
		server.losesAnswerOf = "confirm"
		process().reenrolls()
		assertPaired(boot = 0, token = OLD, candidate = 1)
		server.losesAnswerOf = null
		process().jobRuns()
		assertPaired(boot = 1, token = "id:new1")
	}

	@Test
	fun `the candidate is stored once the proof is in and before the confirm is sent`() {
		restart(1)
		val candidates = mutableMapOf<String, RelayKey?>()
		server.onCall = { candidates[it] = ledger.candidate() }
		process().reenrolls()
		assertNull(candidates.getValue("enroll"))
		assertEquals(boots[1].relayKey, candidates.getValue("confirm"))
	}

	@Test
	fun `a restart between the hourly lookup and anything after it breaks nothing`() {
		server.records[record] = "id:rotated"
		onceAfter("lookup") { restart(1) }
		process().hourlyCheck()
		assertEquals(listOf("lookup"), server.calls)
		assertEquals(boots[0].relayKey, ledger.relayKey())
		assertEquals("id:rotated", ledger.fcmToken())
		assertNull(ledger.broken())
		process().reenrolls()
		assertPaired(boot = 1, token = "id:new1")
	}

	@Test
	fun `a restart between a try's lookup and anything after it breaks nothing`() {
		server.records[record] = OLD
		ledger.beginReenroll()
		onceAfter("lookup") { restart(1) }
		process().flow.tryNow()
		assertEquals(listOf("lookup"), server.calls)
		assertPaired(boot = 0, token = OLD)
		process().jobRuns()
		assertPaired(boot = 1, token = "id:new1")
	}

	@Test
	fun `a second restart between the key fetch and the enroll proves nothing, confirms nothing and starts over`() {
		restart(1)
		process().hourlyCheck()
		onceAfter("lookup") { restart(2) }
		process().jobRuns()
		assertPaired(boot = 0, token = OLD)
		assertEquals(setOf(record), server.pending)
		assertEquals(emptyMap<RelayRecord, String>(), server.records)
		assertEquals(listOf("lookup", "lookup") + List(5) { "enroll" }, server.calls)
		process().jobRuns()
		assertPaired(boot = 2, token = "id:new1")
	}

	@Test
	fun `a second restart between the enroll and the confirm starts over`() {
		restart(1)
		process().hourlyCheck()
		onceAfter("enroll") { restart(2) }
		process().jobRuns()
		assertPaired(boot = 0, token = OLD, candidate = 1)
		assertEquals(emptyMap<RelayRecord, String>(), server.records)
		process().jobRuns()
		assertPaired(boot = 2, token = "id:new1")
	}

	@Test
	fun `a second restart after the confirm starts over`() {
		googleIsSlowAfterARestart()
		restart(2)
		server.googleIsSlow = false
		process().jobRuns()
		assertPaired(boot = 2, token = "id:new2")
	}

	@Test
	fun `a second restart while a slow token is polled for starts over`() {
		restart(1)
		server.googleIsSlow = true
		process().hourlyCheck()
		onceAfter("confirm") { restart(2) }
		process().jobRuns()
		assertPaired(boot = 0, token = OLD, candidate = 1)
		server.googleIsSlow = false
		process().jobRuns()
		assertPaired(boot = 2, token = "id:new2")
	}

	@Test
	fun `a new gone overwrites the candidate, even when no proof follows it`() {
		googleIsSlowAfterARestart()
		restart(2)
		val process = process()
		process.waits.proof = null
		process.jobRuns()
		assertPaired(boot = 0, token = OLD)
		process().jobRuns()
		assertPaired(boot = 0, token = OLD, candidate = 2)
	}

	@Test
	fun `a gone under the candidate's own key keeps it for a confirm still on its way`() {
		restart(1)
		process().hourlyCheck()
		server.answer = { if (it == "confirm") retry() else null }
		process().jobRuns()
		assertPaired(boot = 0, token = OLD, candidate = 1)
		server.answer = { if (it == "enroll") failed(ServerOutcome.Exists) else null }
		process().jobRuns()
		assertPaired(boot = 0, token = OLD, candidate = 1)
		server.confirm(RelayFixtures.enrollment(), RelayFixtures.PROOF_CODE)
		process().hourlyCheck()
		assertPaired(boot = 1, token = "id:new1")
	}

	@Test
	fun `only a proof of the candidate is waited for, from before the enroll is sent`() {
		restart(1)
		process().hourlyCheck()
		val process = process()
		val waitedFor = mutableListOf<Set<RelayKey>>()
		server.onCall = { if (it == "enroll") waitedFor += process.waits.proofKeys }
		process.jobRuns()
		assertEquals(listOf(setOf(boots[1].relayKey)), waitedFor)
	}

	@Test
	fun `a move waits for a proof of the pinned server or the candidate, from before the update is sent`() {
		googleIsSlowAfterARestart()
		ledger.endpointChanged("relay-a", next)
		val process = process()
		val waitedFor = mutableListOf<Set<RelayKey>>()
		server.onCall = { if (it == "update") waitedFor += process.waits.proofKeys }
		process.maintenance.moveEndpoint(process.waits)
		assertEquals(listOf(setOf(boots[0].relayKey, boots[1].relayKey)), waitedFor)
	}

	@Test
	fun `a proof signed by the old key does not confirm anything`() {
		restart(1)
		process().hourlyCheck()
		val process = process()
		process.waits.signer = { boots[0].relayKey }
		process.jobRuns()
		assertPaired(boot = 0, token = OLD)
		assertTrue("confirm" !in server.calls)
	}

	private fun inbox() = RelayInbox(ledger, attested = { server.attested })

	@Test
	fun `a resync signed with the new key before the commit changes nothing and loses nothing`() {
		restart(1)
		assertNull(inbox().take(boots[1].resync(device.now + 1, "id:new1"), "relay-a"))
		assertPaired(boot = 0, token = OLD)
		googleIsSlowAfterARestart()
		assertNull(inbox().take(boots[1].resync(device.now + 2, "id:new1"), "relay-a"))
		assertPaired(boot = 0, token = OLD, candidate = 1)
		server.googleAnswers()
		process().jobRuns()
		assertPaired(boot = 1, token = "id:new1")
	}

	@Test
	fun `a late resync signed with the old key after the commit changes nothing`() {
		restart(1)
		process().reenrolls()
		assertNull(inbox().take(boots[0].resync(device.now + 1, OLD), "relay-a"))
		assertPaired(boot = 1, token = "id:new1")
		val rotated = inbox().take(boots[1].resync(device.now + 2, "id:rotated"), "relay-a") as RelayResync
		assertEquals("id:rotated", rotated.fcmToken)
	}

	@Test
	fun `a server that answers 503 everywhere for days breaks nothing and gives up nothing`() {
		restart(1)
		val before = device.pairing.values.toMap()
		server.answer = { retry(afterMs = 30_000) }
		val until = device.now + 5 * DAY
		while (device.now < until) {
			process().hourlyCheck()
			process().jobRuns()
			process().appOpens()
		}
		val bookkeeping = setOf("check_put_off_until", "last_check")
		assertEquals(before - bookkeeping, device.pairing.values - bookkeeping)
		assertPaired(boot = 0, token = OLD)
		server.answer = { null }
		process().reenrolls()
		assertPaired(boot = 1, token = "id:new1")
	}

	@Test
	fun `a server that answers 503 everywhere in the middle of a re-enrollment keeps the candidate`() {
		googleIsSlowAfterARestart()
		server.answer = { retry(afterMs = 30_000) }
		val until = device.now + 5 * DAY
		while (device.now < until) {
			process().hourlyCheck()
			process().jobRuns()
		}
		assertPaired(boot = 0, token = OLD, candidate = 1)
		server.answer = { null }
		server.googleAnswers()
		process().hourlyCheck()
		assertPaired(boot = 1, token = "id:new1")
	}

	@Test
	fun `enrollment closed for days begins one run after another`() {
		restart(1)
		server.answer = { if (it == "enroll") retry(afterMs = 30_000) else null }
		val until = device.now + 2 * DAY
		while (device.now < until) {
			process().hourlyCheck()
			process().jobRuns()
		}
		assertPaired(boot = 0, token = OLD)
		assertTrue(ledger.reenrollRun()!!.number > 5)
		server.answer = { null }
		repeat(2) { process().reenrolls() }
		assertPaired(boot = 1, token = "id:new1")
	}

	@Test
	fun `a live record under a key that is neither pinned nor the candidate breaks the pairing`() {
		for (state in listOf(ready("id:elsewhere"), registering())) {
			for (candidate in listOf(null, boots[1].relayKey)) {
				for (checking in listOf<() -> Unit>({ process().hourlyCheck() }, { assertEquals(Reenrollment.Over, process().reenroller.attempt()) })) {
					candidate?.let { ledger.nominate(ledger.target()!!, it) }
					server.serverKeys = boots[2].keys()
					server.answer = { state }
					checking()
					assertBroken(RelayBreak.RelayKeyChanged)
					assertEquals(candidate, ledger.candidate())
					device.pairing.values -= listOf("broken", "candidate_relay_key")
				}
			}
		}
	}

	@Test
	fun `an answer without keys neither adopts nor breaks`() {
		for (reply in listOf(ready("id:elsewhere"), registering(), failed(ServerOutcome.Gone))) {
			val keyless = object : AttestablePushServer by server {
				override fun lookup(record: RelayRecord) = reply
			}
			RelayMaintenance(ledger, keyless, settled = { true }).check(force = true)
			val reenroller = RelayReenroller(
				ledger = ledger,
				server = keyless,
				waits = FakeWaits(),
				setupInProgress = { false },
				settled = { true },
			)
			assertEquals(Reenrollment.Later(null), reenroller.attempt())
			assertPaired(boot = 0, token = OLD)
			device.now += DAY
		}
	}

	@Test
	fun `a record rejected under any key breaks as it did before`() {
		for (boot in boots) {
			server.serverKeys = boot.keys()
			server.answer = { ServerReply(ServerOutcome.Done, state = RecordState.Rejected) }
			process().hourlyCheck()
			assertBroken(RelayBreak.RecordGone)
			ledger.clearBreak("relay-a", RelayBreak.RecordGone)
		}
	}

	@Test
	fun `a live record under another relay key breaks a pairing without a stored VAPID key`() {
		device.pairing.values -= "vapid_key"
		server.serverKeys = boots[1].keys()
		server.records[record] = "id:new1"
		process().hourlyCheck()
		assertBroken(RelayBreak.RelayKeyChanged)
	}

	@Test
	fun `a pairing broken by a key change is healed only by a live record under the pinned key`() {
		ledger.nominate(ledger.target()!!, boots[1].relayKey)
		ledger.markBroken(RelayBreak.RelayKeyChanged, "relay-a")
		for (boot in boots.indices) {
			restart(boot)
			process().reenrolls()
			assertBroken(RelayBreak.RelayKeyChanged)
			assertNull(ledger.reenrollRun())
			assertNull(device.scheduledMs)
		}
		for (boot in listOf(1, 2)) {
			server.serverKeys = boots[boot].keys()
			server.records[record] = "id:elsewhere"
			process().hourlyCheck()
			assertBroken(RelayBreak.RelayKeyChanged)
		}
		server.serverKeys = boots[0].keys()
		server.records[record] = OLD
		process().hourlyCheck()
		assertPaired(boot = 0, token = OLD, candidate = 1)
	}

	@Test
	fun `a broken pairing whose record is gone asks for no new enrollment`() {
		restart(1)
		for (reason in RelayBreak.entries) {
			ledger.markBroken(reason, "relay-a")
			device.now += DAY
			assertEquals(reason.name, Upkeep.Done, process().maintenance.check(force = true))
			ledger.clearBreak("relay-a", reason)
		}
		device.now += DAY
		assertEquals(Upkeep.Gone, process().maintenance.check(force = true))
	}

	@Test
	fun `a fresh setup and a forget clear the candidate and take the VAPID key with them`() {
		googleIsSlowAfterARestart()
		server.issuedUnder["id:setup"] = server.serverKeys.relayKey
		ledger.commit(
			device.commitment(
				"id:setup",
				RelayFixtures.enrollment(),
				instance = "relay-b",
				vapidKey = OTHER_VAPID,
			),
		)
		assertNull(ledger.candidate())
		assertEquals(OTHER_VAPID, ledger.vapidKey())
		ledger.nominate(ledger.target()!!, boots[2].relayKey)
		assertNotNull(ledger.candidate())
		ledger.forget()
		assertNull(ledger.candidate())
		assertNull(ledger.vapidKey())
	}

	private val next = RelayEnrollment.of("https://up.example.net/next", RelayFixtures.SMALL_P256DH, RelayFixtures.AUTH)!!

	private fun moves(): Upkeep {
		ledger.endpointChanged("relay-a", next)
		val process = process()
		return process.maintenance.moveEndpoint(process.waits)
	}

	@Test
	fun `an endpoint move of a record the candidate holds pins the candidate with the token`() {
		googleIsSlowAfterARestart()
		server.googleAnswers()
		server.googleIsSlow = false
		assertEquals(Upkeep.Done, moves())
		assertEquals(next, ledger.enrollment())
		process().registrar.register()
		assertPaired(boot = 1, token = "id:new1")
	}

	@Test
	fun `an endpoint move of a record the candidate holds without a token keeps the candidate`() {
		googleIsSlowAfterARestart()
		assertEquals(Upkeep.Done, moves())
		assertEquals(next, ledger.enrollment())
		assertPaired(boot = 0, token = OLD, candidate = 1)
		server.googleAnswers()
		process().hourlyCheck()
		assertPaired(boot = 1, token = "id:new1")
	}

	@Test
	fun `an endpoint move under keys that are neither pinned nor the candidate's breaks`() {
		server.records[record] = OLD
		server.serverKeys = boots[2].keys()
		assertEquals(Upkeep.Done, moves())
		assertBroken(RelayBreak.RelayKeyChanged)
		assertTrue("confirm" !in server.calls)
	}

	@Test
	fun `an endpoint move after a restart is enrolled again at the new endpoint`() {
		restart(1)
		assertEquals(Upkeep.Gone, moves())
		process().flow.recordGone(spread = true)
		process().jobRuns()
		assertEquals(next, ledger.enrollment())
		assertPaired(boot = 1, token = "id:new1")
	}

	@Test
	fun `a restart between an endpoint update and its confirm is enrolled again at the new endpoint`() {
		server.records[record] = OLD
		onceAfter("update") { restart(1) }
		assertEquals(Upkeep.Gone, moves())
		assertEquals(next, ledger.enrollment())
		assertPaired(boot = 0, token = OLD)
		process().flow.recordGone(spread = true)
		process().jobRuns()
		assertPaired(boot = 1, token = "id:new1")
	}
}
