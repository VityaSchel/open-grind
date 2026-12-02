package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.opengrind.push.RelayBreak
import org.opengrind.push.relay.FakeServer.Companion.failed
import org.opengrind.push.relay.FakeServer.Companion.ready
import org.opengrind.push.relay.ReenrollDevice.Companion.OLD
import org.opengrind.push.relay.RelayFixtures.OTHER_VAPID
import org.opengrind.push.relay.RelayFixtures.boots

class CustomServerRestartTest {
	private val device = ReenrollDevice(attested = false)
	private val server = device.server
	private val process = ReenrollProcess(device)
	private val ledger = process.ledger
	private val record = RelayFixtures.enrollment().record

	private fun assertBroken(reason: RelayBreak) {
		assertEquals(reason, ledger.broken())
		assertEquals(boots[0].relayKey, ledger.relayKey())
		assertEquals(OLD, ledger.fcmToken())
		assertNull(ledger.candidate())
	}

	@Test
	fun `a changed key still breaks the pairing at the hourly check, before any lookup`() {
		server.records[record] = "id:new1"
		server.serverKeys = boots[1].keys()
		process.hourlyCheck()
		assertBroken(RelayBreak.RelayKeyChanged)
		assertEquals(listOf("check"), server.calls)
	}

	@Test
	fun `a changed key still breaks the pairing when its record is enrolled again`() {
		server.restart(boots[1].keys())
		assertEquals(Reenrollment.Over, process.reenroller.attempt())
		assertBroken(RelayBreak.RelayKeyChanged)
		assertEquals(listOf("lookup", "check"), server.calls)
	}

	@Test
	fun `a resync signed by another key still breaks the pairing`() {
		val inbox = RelayInbox(ledger, attested = { server.attested })
		assertNull(inbox.take(boots[1].resync(device.now + 1, "id:new1"), "relay-a"))
		assertBroken(RelayBreak.RelayKeyChanged)
	}

	@Test
	fun `the same key is enrolled again at once and no keys are expected of it`() {
		server.restart()
		process.hourlyCheck()
		assertEquals(listOf("check", "lookup", "lookup", "check", "enroll", "confirm"), server.calls)
		assertEquals("id:new1", ledger.fcmToken())
		assertEquals(boots[0].relayKey, ledger.relayKey())
		assertNull(ledger.candidate())
	}

	@Test
	fun `the keys of an answer are ignored, whatever they are`() {
		for (keys in listOf(boots[1].keys(), boots[0].keys(OTHER_VAPID), null)) {
			server.answer = { if (it == "lookup") ready("id:rotated").under(keys) else null }
			assertEquals(Reenrollment.Later(null, adopted = true), process.reenroller.attempt())
			assertEquals("id:rotated", ledger.fcmToken())
			server.answer = { if (it == "lookup") ready(OLD).under(keys) else null }
			repeat(3) {
				device.now += PairingBench.DAY
				process.hourlyCheck()
			}
			assertEquals(OLD, ledger.fcmToken())
			assertNull(ledger.broken())
		}
	}

	@Test
	fun `the keys of a gone are ignored too, and only the pinned key's proof is waited for`() {
		val waitedFor = mutableListOf<Set<RelayKey>>()
		server.onCall = { if (it == "enroll") waitedFor += process.waits.proofKeys }
		for (keys in listOf(boots[1].keys(), boots[0].keys(OTHER_VAPID))) {
			server.answer = { if (it == "lookup") failed(ServerOutcome.Gone).under(keys) else null }
			server.restart()
			assertEquals(Reenrollment.Enrolled, process.reenroller.attempt())
			assertEquals(boots[0].relayKey, ledger.relayKey())
			assertNull(ledger.candidate())
		}
		assertEquals(List(2) { setOf(boots[0].relayKey) }, waitedFor)
	}

	@Test
	fun `the keys of a move's answer are ignored, and only the pinned key's proof is waited for`() {
		for (keys in listOf(boots[1].keys(), boots[0].keys(OTHER_VAPID))) {
			val next = RelayFixtures.enrollment(to = "https://up.example.net/next")
			ledger.endpointChanged("relay-a", next)
			server.answer = { if (it == "update") ServerReply(ServerOutcome.Done).under(keys) else ready("id:moved") }
			assertEquals(Upkeep.Done, process.maintenance.moveEndpoint(process.waits))
			assertEquals(setOf(boots[0].relayKey), process.waits.proofKeys)
			assertEquals(next, ledger.enrollment())
			assertEquals("id:moved", ledger.fcmToken())
			assertEquals(boots[0].relayKey, ledger.relayKey())
			assertNull(ledger.candidate())
			assertNull(ledger.broken())
		}
	}

	@Test
	fun `a pairing without a stored VAPID key is enrolled again`() {
		device.pairing.values -= "vapid_key"
		server.restart()
		process.hourlyCheck()
		assertEquals("id:new1", ledger.fcmToken())
		assertNull(ledger.broken())
	}
}
