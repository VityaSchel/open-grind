package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.opengrind.push.RelayBreak
import org.opengrind.push.relay.FakeServer.Companion.retry
import org.opengrind.push.relay.PairingBench.Companion.DAY
import org.opengrind.push.relay.ReenrollDevice.Companion.OLD
import org.opengrind.push.relay.RelayFixtures.OTHER_VAPID
import org.opengrind.push.relay.RelayFixtures.boots

class ChangedVapidKeyTest {
	private val device = ReenrollDevice(attested = true)
	private val server = device.server
	private val record = RelayFixtures.enrollment().record

	private fun process() = ReenrollProcess(device)

	private val ledger: RelayLedger
		get() = process().ledger

	private fun restart(boot: Int, vapidKey: String = RelayFixtures.VAPID) = server.restart(boots[boot].keys(vapidKey))

	private fun hourly() {
		process().hourlyCheck()
		process().jobRuns()
	}

	private fun assertWaiting() {
		assertNull(ledger.broken())
		assertNull(ledger.candidate())
		assertEquals(boots[0].relayKey, ledger.relayKey())
		assertEquals(OLD, ledger.fcmToken())
		assertFalse("enroll" in server.calls)
		assertFalse("confirm" in server.calls)
	}

	private fun assertBroken() {
		assertEquals(RelayBreak.Unregistered, ledger.broken())
		assertEquals(boots[0].relayKey, ledger.relayKey())
		assertEquals(OLD, ledger.fcmToken())
		assertFalse("enroll" in server.calls)
	}

	private fun brokenAfter(asking: () -> Unit = ::hourly): Long {
		asking()
		assertWaiting()
		val began = device.now
		while (ledger.broken() == null) {
			assertWaiting()
			asking()
			assertFalse("waited ${device.now - began} s", device.now - began > 2 * DAY)
		}
		assertBroken()
		return device.now - began
	}

	private fun assertADay(lasted: Long) = assertTrue("$lasted s", lasted in DAY until DAY + 4_000)

	@Test
	fun `a changed VAPID key with a changed relay key enrolls nothing and breaks visibly after a day`() {
		restart(1, OTHER_VAPID)
		assertADay(brokenAfter())
		assertNull(ledger.reenrollRun())
		assertNull(device.scheduledMs)
	}

	@Test
	fun `a changed VAPID key alone enrolls nothing and breaks visibly after a day`() {
		restart(0, OTHER_VAPID)
		assertADay(brokenAfter())
	}

	@Test
	fun `a live record under a changed VAPID key adopts nothing and breaks visibly after a day`() {
		for (boot in boots.indices) {
			ledger.nominate(ledger.target()!!, boots[1].relayKey)
			server.serverKeys = boots[boot].keys(OTHER_VAPID)
			server.records[record] = "id:elsewhere"
			hourly()
			assertNull(ledger.broken())
			assertEquals(OLD, ledger.fcmToken())
			device.now += DAY
			hourly()
			assertBroken()
			ledger.clearBreak("relay-a", RelayBreak.Unregistered)
			device.pairing.values -= "vapid_differs_since"
		}
	}

	@Test
	fun `the tries of a run under way enroll nothing and break visibly after a day`() {
		restart(1, OTHER_VAPID)
		assertADay(
			brokenAfter {
				device.now += 3_600
				ledger.beginReenroll()
				process().flow.tryNow()
			},
		)
	}

	@Test
	fun `a lost record is not enrolled again while the VAPID key differs, hourly or on opening the app`() {
		restart(1, OTHER_VAPID)
		process().hourlyCheck()
		assertNull(ledger.reenrollRun())
		device.now += RelayMaintenance.CHECK_INTERVAL_SECONDS
		process().appOpens()
		assertNull(ledger.reenrollRun())
		assertWaiting()
	}

	@Test
	fun `another wrong key at every restart does not start the day again`() {
		var restarts = 0
		restart(1, OTHER_VAPID)
		assertADay(
			brokenAfter {
				restarts += 1
				restart(restarts % 3, if (restarts % 2 == 0) OTHER_VAPID else "stranger")
				hourly()
			},
		)
	}

	@Test
	fun `the right key within the day enrolls again and forgets the wait`() {
		restart(1, OTHER_VAPID)
		repeat(20) { hourly() }
		assertWaiting()
		restart(2)
		hourly()
		assertEquals(boots[2].relayKey, ledger.relayKey())
		assertEquals("id:new1", ledger.fcmToken())
		assertFalse("vapid_differs_since" in device.pairing)
	}

	@Test
	fun `one answer under the right key starts the day again`() {
		server.serverKeys = boots[0].keys(OTHER_VAPID)
		server.records[record] = OLD
		repeat(20) { hourly() }
		assertWaiting()
		server.serverKeys = boots[0].keys()
		hourly()
		server.serverKeys = boots[0].keys(OTHER_VAPID)
		assertADay(brokenAfter())
	}

	@Test
	fun `a match seen by a try counts too`() {
		server.serverKeys = boots[0].keys(OTHER_VAPID)
		server.records[record] = OLD
		hourly()
		assertNotNull(device.pairing.values["vapid_differs_since"])
		server.serverKeys = boots[0].keys()
		process().reenroller.attempt()
		assertNull(device.pairing.values["vapid_differs_since"])
	}

	@Test
	fun `503 starts nothing, even from a server whose key differs`() {
		restart(1, OTHER_VAPID)
		server.answer = { retry(afterMs = 30_000) }
		val until = device.now + 3 * DAY
		while (device.now < until) {
			process().hourlyCheck()
			ledger.beginReenroll()
			process().flow.tryNow()
		}
		assertFalse("vapid_differs_since" in device.pairing)
		assertWaiting()
		server.answer = { null }
		ledger.endReenroll(ledger.reenrollRun()!!)
		device.scheduledMs = null
		assertADay(brokenAfter())
	}

	@Test
	fun `503 and no answer break nothing however long they last`() {
		restart(1, OTHER_VAPID)
		hourly()
		val began = device.pairing.values["vapid_differs_since"]
		for (keys in listOf(server.serverKeys, null)) {
			server.answer = { retry().under(keys) }
			val until = device.now + 3 * DAY
			while (device.now < until) {
				process().hourlyCheck()
				process().reenroller.attempt()
			}
			assertWaiting()
			assertEquals(began, device.pairing.values["vapid_differs_since"])
		}
	}

	@Test
	fun `a clock set back starts the day again instead of stopping it`() {
		restart(1, OTHER_VAPID)
		hourly()
		device.now -= 30 * DAY
		assertADay(brokenAfter())
	}

	@Test
	fun `a live pairing without a stored VAPID key is left alone`() {
		device.pairing.values -= "vapid_key"
		server.serverKeys = boots[0].keys(OTHER_VAPID)
		server.records[record] = OLD
		repeat(50) { hourly() }
		assertFalse("vapid_differs_since" in device.pairing)
		assertWaiting()
	}

	@Test
	fun `a pairing without a stored VAPID key is not enrolled again and breaks visibly after a day`() {
		for (boot in listOf(0, 1)) {
			device.pairing.values -= listOf("vapid_key", "vapid_differs_since", "broken")
			restart(boot)
			assertADay(brokenAfter())
		}
	}

	@Test
	fun `a VAPID key put back after the day does not undo the break`() {
		restart(1, OTHER_VAPID)
		brokenAfter()
		restart(2)
		hourly()
		assertBroken()
	}

	@Test
	fun `an endpoint move waits too, and then breaks visibly`() {
		val next = RelayEnrollment.of("https://up.example.net/next", RelayFixtures.SMALL_P256DH, RelayFixtures.AUTH)!!
		ledger.endpointChanged("relay-a", next)
		server.records[record] = OLD
		for (boot in listOf(0, 2)) {
			server.serverKeys = boots[boot].keys(OTHER_VAPID)
			val process = process()
			assertEquals(Upkeep.Retry, process.maintenance.moveEndpoint(process.waits))
			assertEquals(RelayBreak.EndpointChanged, ledger.broken())
			assertEquals(next, ledger.nextEnrollment())
		}
		device.now += DAY
		val process = process()
		process.maintenance.moveEndpoint(process.waits)
		assertBroken()
		assertNull(ledger.nextEnrollment())
		assertFalse("confirm" in server.calls)
	}

	@Test
	fun `a day that passes while an endpoint move waits breaks at the hourly check too`() {
		ledger.endpointChanged("relay-a", next = null)
		server.serverKeys = boots[1].keys(OTHER_VAPID)
		server.records[record] = OLD
		process().maintenance.check(force = true)
		assertEquals(RelayBreak.EndpointChanged, ledger.broken())
		device.now += DAY
		process().maintenance.check(force = true)
		assertBroken()
	}

	@Test
	fun `a fresh setup and a forget forget the wait`() {
		restart(1, OTHER_VAPID)
		for (undo in listOf<() -> Unit>(
			{ ledger.forget() },
			{ ledger.commit(device.commitment("id:setup", RelayFixtures.enrollment(), instance = "relay-b")) },
		)) {
			hourly()
			assertNotNull(device.pairing.values["vapid_differs_since"])
			undo()
			assertFalse("vapid_differs_since" in device.pairing)
			ledger.commit(device.commitment(OLD, RelayFixtures.enrollment(), vapidKey = RelayFixtures.VAPID))
		}
	}

	@Test
	fun `the day is twenty-four hours to the second`() {
		ledger.vapidKeyDiffers("relay-a", boots[0].keys(OTHER_VAPID), gone = true)
		for ((elapsed, broken) in listOf(DAY - 1 to null, 1L to RelayBreak.Unregistered)) {
			device.now += elapsed
			assertTrue(ledger.vapidKeyDiffers("relay-a", boots[0].keys(OTHER_VAPID), gone = true))
			assertEquals(broken, ledger.broken())
		}
	}

	@Test
	fun `another pairing's answer counts for nothing`() {
		assertFalse(ledger.vapidKeyDiffers("relay-b", boots[0].keys(OTHER_VAPID), gone = true))
		assertFalse("vapid_differs_since" in device.pairing)
	}
}
