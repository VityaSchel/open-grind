package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.opengrind.push.MemoryPreferences
import org.opengrind.push.RelayBreak
import org.opengrind.push.RelayCommitment
import org.opengrind.push.relay.FakeServer.Companion.failed
import org.opengrind.push.relay.FakeServer.Companion.ready
import org.opengrind.push.relay.PairingBench.Companion.DAY
import org.opengrind.push.relay.PairingBench.Companion.PROFILE
import org.opengrind.push.relay.RelayFixtures.OTHER_VAPID
import org.opengrind.push.relay.RelayFixtures.boots

class AttestedAnswersTest {
	private val bench = PairingBench()
	private val ledger = bench.ledger
	private val store = bench.store
	private val server = FakeServer(attested = true)
	private val alarms = RelayAlarmLog(MemoryPreferences())
	private val maintenance = RelayMaintenance(ledger, server, alarms)
	private val bookkeeping = setOf("last_check", "check_put_off_until")

	init {
		bench.pair("relay-a", token = OLD)
	}

	private fun check() = maintenance.check(force = true).also { bench.now += DAY }

	private fun assertChangesNothing(expected: Upkeep, reply: ServerReply) {
		val before = store.values - bookkeeping
		server.lookup = { reply }
		assertEquals("${reply.outcome}", expected, check())
		assertEquals("${reply.outcome}", before, store.values - bookkeeping)
	}

	private val failures = listOf(
		ServerOutcome.Unverified to Upkeep.Unverified,
		ServerOutcome.Outdated to Upkeep.Outdated,
	)

	@Test
	fun `a failed check stops whatever the pairing is broken by`() {
		for (reason in RelayBreak.entries) {
			ledger.markBroken(reason, "relay-a")
			for ((outcome, upkeep) in failures) assertChangesNothing(upkeep, failed(outcome))
			ledger.clearBreak("relay-a", reason)
		}
	}

	@Test
	fun `a failed check stops a pairing without a stored VAPID key`() {
		store.values -= "vapid_key"
		for ((outcome, upkeep) in failures) assertChangesNothing(upkeep, failed(outcome))
	}

	@Test
	fun `an answer no lookup should give changes nothing and is asked again later`() {
		for (outcome in listOf(
			ServerOutcome.DestinationRejected,
			ServerOutcome.DestinationFull,
			ServerOutcome.Exists,
			ServerOutcome.Refused,
			ServerOutcome.KeysChanged,
		)) {
			assertChangesNothing(Upkeep.Done, failed(outcome))
			assertFalse(ledger.checkPutOff())
		}
	}

	@Test
	fun `a token without a ready record is not adopted`() {
		for (state in listOf(RecordState.Registering, null)) {
			assertChangesNothing(Upkeep.Done, ServerReply(ServerOutcome.Done, state = state, fcmToken = "id:early"))
		}
	}

	@Test
	fun `a ready record without a token changes nothing`() {
		assertChangesNothing(Upkeep.Done, ServerReply(ServerOutcome.Done, state = RecordState.Ready))
	}

	@Test
	fun `a check under a changed VAPID key counts as made and is not put off`() {
		for (reply in listOf(ready("id:elsewhere"), failed(ServerOutcome.Gone), failed(ServerOutcome.CredentialRejected))) {
			bench.pair("relay-a", token = OLD)
			server.lookup = { reply.under(boots[0].keys(OTHER_VAPID)) }
			assertEquals(Upkeep.Done, maintenance.check(force = true))
			assertFalse(ledger.checkPutOff())
			assertFalse(ledger.checkDue(RelayMaintenance.CHECK_SPACING_SECONDS))
			assertEquals(OLD, ledger.fcmToken())
			assertNull(ledger.broken())
		}
	}

	@Test
	fun `a key change is not healed under another relay key, not even while signing out`() {
		ledger.markBroken(RelayBreak.RelayKeyChanged, "relay-a")
		ledger.retire()
		for (boot in listOf(1, 2)) {
			assertChangesNothing(Upkeep.Done, ready(OLD).under(boots[boot].keys()))
			assertEquals(RelayBreak.RelayKeyChanged, ledger.broken())
		}
	}

	@Test
	fun `a pairing without an enrollment has nothing to look up`() {
		store.values -= "to"
		assertEquals(Upkeep.Done, check())
		assertEquals(emptyList<String>(), server.calls)
	}

	@Test
	fun `an answer to a pairing replaced meanwhile by one with another VAPID key adopts nothing`() {
		server.lookup = {
			ledger.commit(
				RelayCommitment(
					instance = "relay-b",
					relayKeyHex = boots[0].relayKey.hex,
					vapidKey = OTHER_VAPID,
					profileId = PROFILE,
					fcmToken = OLD,
					enrollment = RelayFixtures.enrollment(to = "https://push.example.net/up/relay-a"),
					resyncTs = bench.now,
				),
			)
			ready("id:elsewhere").under(boots[0].keys())
		}
		assertEquals(Upkeep.Done, check())
		assertEquals("relay-b", ledger.instance())
		assertEquals(OLD, ledger.fcmToken())
		assertNull(ledger.broken())
		assertFalse("vapid_differs_since" in store)
		assertTrue(ledger.paired())
	}

	private val next = RelayFixtures.enrollment(to = "https://up.example.net/next")

	private fun moves(answeredUnder: ServerKeys): Upkeep {
		ledger.endpointChanged("relay-a", next)
		server.serverKeys = answeredUnder
		return maintenance.moveEndpoint(FakeWaits())
	}

	@Test
	fun `a move the pinned server makes leaves the candidate a candidate`() {
		ledger.nominate(ledger.target()!!, boots[1].relayKey)
		assertEquals(Upkeep.Done, moves(answeredUnder = boots[0].keys()))
		assertEquals(next, ledger.enrollment())
		assertEquals(FakeServer.TOKEN, ledger.fcmToken())
		assertEquals(boots[0].relayKey, ledger.relayKey())
		assertEquals(boots[1].relayKey, ledger.candidate())
	}

	@Test
	fun `a pairing without a stored VAPID key is moved and waits for nothing`() {
		store.values -= "vapid_key"
		assertEquals(Upkeep.Done, moves(answeredUnder = boots[0].keys(OTHER_VAPID)))
		assertEquals(next, ledger.enrollment())
		assertNull(ledger.broken())
		assertFalse("vapid_differs_since" in store)
	}

	@Test
	fun `a move under another relay key with the right VAPID key ends the wait for it`() {
		assertTrue(ledger.vapidKeyDiffers("relay-a", boots[0].keys(OTHER_VAPID), gone = false))
		assertTrue("vapid_differs_since" in store)
		assertEquals(Upkeep.Done, moves(answeredUnder = boots[2].keys()))
		assertEquals(RelayBreak.RelayKeyChanged, ledger.broken())
		assertFalse("vapid_differs_since" in store)
	}

	private fun attempt() = RelayReenroller(
		ledger = ledger,
		alarms = alarms,
		server = server,
		waits = FakeWaits(),
		setupInProgress = { false },
	).attempt()

	@Test
	fun `a try under a changed VAPID key comes back later until the day is over`() {
		server.lookup = { failed(ServerOutcome.Gone).under(boots[1].keys(OTHER_VAPID)) }
		assertEquals(Reenrollment.Later(null), attempt())
		assertNull(ledger.broken())
		bench.now += DAY
		assertEquals(Reenrollment.Over, attempt())
		assertEquals(RelayBreak.Unregistered, ledger.broken())
		assertEquals(listOf("lookup", "lookup"), server.calls)
	}

	@Test
	fun `a try for a pairing without a stored VAPID key waits a day for a lost record only`() {
		store.values -= "vapid_key"
		server.lookup = { ready(OLD) }
		assertEquals(Reenrollment.Later(null), attempt())
		assertFalse("vapid_differs_since" in store)
		server.lookup = { failed(ServerOutcome.Gone) }
		assertEquals(Reenrollment.Later(null), attempt())
		assertTrue("vapid_differs_since" in store)
		assertEquals(listOf("lookup", "lookup"), server.calls)
	}

	private companion object {
		const val OLD = "id:t0"
	}
}
