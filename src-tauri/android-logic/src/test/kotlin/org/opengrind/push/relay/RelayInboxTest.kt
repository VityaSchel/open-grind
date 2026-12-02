package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.opengrind.push.RelayBreak
import org.opengrind.push.relay.PairingBench.Companion.NOW
import org.opengrind.push.relay.RelayFixtures.boots

class RelayInboxTest {
	private val bench = PairingBench()
	private val ledger = bench.ledger
	private val asked = mutableListOf<Unit>()
	private val push = """{"type":"push","ts":$NOW,"data":{"body":"hey"}}"""

	private fun inbox(attested: Boolean) = RelayInbox(ledger, attested = { asked += Unit; attested })

	@Test
	fun `a message signed by the pinned key is taken once`() {
		for (attested in listOf(true, false)) {
			bench.pair("relay-a")
			val envelope = boots[0].signs(push)
			assertTrue(inbox(attested).take(envelope, "relay-a") is RelayPush)
			assertNull(inbox(attested).take(envelope, "relay-a"))
		}
		assertEquals(emptyList<Unit>(), asked)
	}

	@Test
	fun `a message signed by any other key is dropped and not remembered`() {
		for (attested in listOf(true, false)) {
			bench.pair("relay-a")
			for (envelope in listOf(boots[1].signs(push), RelayFixtures.unsigned(push))) {
				assertNull(inbox(attested).take(envelope, "relay-a"))
				assertFalse(ledger.seen(envelope.signatureHex()))
				assertNull(ledger.broken())
			}
		}
	}

	@Test
	fun `a message signed by the candidate is dropped until it is pinned`() {
		bench.pair("relay-a")
		val target = ledger.target()!!
		ledger.nominate(target, boots[1].relayKey)
		assertNull(inbox(attested = true).take(boots[1].signs(push), "relay-a"))
		ledger.adoptToken(target, "id:t2", repinned = boots[1].relayKey)
		assertTrue(inbox(attested = true).take(boots[1].signs(push), "relay-a") is RelayPush)
	}

	@Test
	fun `a resync naming another key breaks the pairing of a custom server only`() {
		for ((attested, expected) in listOf(true to null, false to RelayBreak.RelayKeyChanged)) {
			bench.pair("relay-a")
			assertNull(inbox(attested).take(boots[1].resync(NOW + 1, "id:t2"), "relay-a"))
			assertEquals(expected, ledger.broken())
			assertEquals(boots[0].relayKey, ledger.relayKey())
			assertEquals("id:t1", ledger.fcmToken())
		}
	}

	@Test
	fun `a resync that another key did not sign breaks nothing`() {
		bench.pair("relay-a")
		val forged = boots[2].signs(
			"""{"type":"resync","ts":$NOW,"fcmToken":"id:t2","relayKey":"${boots[1].relayKey.hex}"}""",
		)
		assertNull(inbox(attested = false).take(forged, "relay-a"))
		assertNull(ledger.broken())
		assertEquals(emptyList<Unit>(), asked)
	}

	@Test
	fun `an alarm of an earlier server is ignored and never taken for a resync`() {
		for (boot in boots) {
			val alarm = boot.signs(
				"""{"type":"alarm","ts":$NOW,"reason":"policy:key","fcmToken":"id:t2","relayKey":"${boot.relayKey.hex}"}""",
			)
			for (attested in listOf(true, false)) {
				bench.pair("relay-a")
				val before = bench.store.values.toMap()
				assertNull(inbox(attested).take(alarm, "relay-a"))
				assertEquals(before, bench.store.values)
			}
		}
		assertEquals(emptyList<Unit>(), asked)
	}

	@Test
	fun `a broken pairing takes nothing`() {
		bench.pair("relay-a")
		ledger.markBroken(RelayBreak.EndpointChanged, "relay-a")
		assertNull(inbox(attested = true).take(boots[0].signs(push), "relay-a"))
	}
}
