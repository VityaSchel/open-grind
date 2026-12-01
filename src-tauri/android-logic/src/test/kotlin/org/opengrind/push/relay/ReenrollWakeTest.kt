package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized
import org.opengrind.push.relay.ReenrollDevice.Companion.OLD

@RunWith(Parameterized::class)
class ReenrollWakeTest(private val attested: Boolean) {
	private val device = ReenrollDevice(attested)
	private val process = ReenrollProcess(device)
	private val ledger = process.ledger

	private fun json(ts: Long) = """{"type":"reenroll","ts":$ts}"""

	private fun signed(ts: Long = device.now) = RelayFixtures.signedBy(json(ts), RelayFixtures.REFERENCE_SCALAR)

	private fun assertIgnored(envelope: SignedEnvelope, why: String) {
		assertTrue(why, process.wake.takes(envelope))
		assertNull(why, device.scheduledMs)
		assertNull(why, ledger.reenrollRun())
	}

	@Test
	fun `a fresh wake signed by the pinned key schedules one job`() {
		assertTrue(process.wake.takes(signed()))
		assertEquals(180_000L, device.scheduledMs)
		assertNotNull(ledger.reenrollRun())
		assertEquals(emptyList<String>(), device.server.calls)
	}

	@Test
	fun `a wake up to an hour off is taken and one further off is not`() {
		for (ts in listOf(device.now - 3600, device.now + 3600)) {
			device.scheduledMs = null
			assertTrue(process.wake.takes(signed(ts)))
			assertNotNull("$ts", device.scheduledMs)
		}
		device.scheduledMs = null
		ledger.endReenroll(ledger.reenrollRun()!!)
		for (ts in listOf(device.now - 3601, device.now + 3601, Long.MIN_VALUE, Long.MAX_VALUE)) {
			assertIgnored(signed(ts), "$ts")
		}
	}

	@Test
	fun `an unsigned wake or one signed by another key is ignored and not remembered`() {
		val unsigned = RelayFixtures.unsigned(json(device.now))
		assertIgnored(unsigned, "unsigned")
		assertFalse(ledger.seen(unsigned.signatureHex()))
		val other = ReenrollDevice(attested)
		val paired = ReenrollProcess(other)
		paired.ledger.commit(
			other.commitment("id:x", RelayFixtures.enrollment(), relayKeyHex = RelayFixtures.SMALL_PUBLIC),
		)
		assertTrue(paired.wake.takes(signed()))
		assertNull(other.scheduledMs)
	}

	@Test
	fun `a wake seen before is ignored`() {
		process.wake.takes(signed())
		val replayed = signed()
		process.wake.takes(replayed)
		val run = ledger.reenrollRun()
		device.scheduledMs = null
		process.wake.takes(replayed)
		assertNull(device.scheduledMs)
		assertEquals(run, ledger.reenrollRun())
	}

	@Test
	fun `a wake a killed process did not finish taking is taken when delivered again`() {
		val wake = signed()
		for (step in 1..3) {
			val fresh = ReenrollDevice(attested)
			try {
				ReenrollProcess(fresh, killBefore = step).wake.takes(wake)
			} catch (e: Killed) {
				assertFalse(ReenrollProcess(fresh).ledger.seen(wake.signatureHex()))
			}
			ReenrollProcess(fresh).wake.takes(wake)
			assertNotNull("killed before step $step", fresh.scheduledMs)
			assertNotNull(ReenrollProcess(fresh).ledger.reenrollRun())
		}
	}

	private val alarm = RelayFixtures.signedBy(
		"""{"type":"alarm","ts":${device.now},"reason":"policy:key"}""",
		RelayFixtures.REFERENCE_SCALAR,
	)

	@Test
	fun `a wake is ignored without a pairing`() {
		ledger.forget()
		assertIgnored(signed(), "nothing paired")
	}

	@Test
	fun `a wake is refused while an alarm is unfinished, and not remembered`() {
		process.alarms.record(RelayAlarm(ts = device.now, reason = "policy:key"), received = device.now)
		val wake = signed()
		assertIgnored(wake, "unfinished alarm")
		assertFalse(ledger.seen(wake.signatureHex()))
	}

	@Test
	fun `a wake is refused at every step of an alarm a killed process left unfinished`() {
		val steps = ReenrollProcess(ReenrollDevice(attested)).apply { killSwitch.fireOn(alarm) }.steps
		for (step in 2..steps) {
			val killed = ReenrollDevice(attested)
			try {
				ReenrollProcess(killed, killBefore = step).killSwitch.fireOn(alarm)
			} catch (e: Killed) {
				killed.worker.clear()
			}
			val restarted = ReenrollProcess(killed)
			assertTrue("step $step", restarted.alarms.unsettled())
			restarted.wake.takes(signed())
			assertNull("step $step", restarted.ledger.reenrollRun())
		}
	}

	@Test
	fun `a wake is honored again once the alarm is settled and the user has paired again`() {
		process.killSwitch.fireOn(alarm)
		assertFalse(process.alarms.unsettled())
		assertNotNull(process.alarms.latest())
		assertIgnored(signed(), "nothing paired")
		ledger.commit(device.commitment("id:again", RelayFixtures.enrollment()))
		assertTrue(process.wake.takes(signed()))
		assertNotNull(device.scheduledMs)
		ReenrollProcess(device).jobRuns()
		assertEquals("id:new1", ReenrollProcess(device).ledger.fcmToken())
		assertNotNull(ReenrollProcess(device).alarms.latest())
	}

	@Test
	fun `a wake at any step of a stop a killed process left unfinished reaches no server`() {
		for (upkeep in listOf(Upkeep.Unverified, Upkeep.Outdated)) {
			val steps = ReenrollProcess(ReenrollDevice(attested)).apply { killSwitch.fireOn(upkeep) }.steps
			for (step in 2..steps) {
				val killed = ReenrollDevice(attested)
				killed.tearingDown = true
				try {
					ReenrollProcess(killed, killBefore = step).killSwitch.fireOn(upkeep)
				} catch (e: Killed) {
					killed.worker.clear()
				}
				val restarted = ReenrollProcess(killed)
				assertTrue("$upkeep step $step", restarted.killSwitch.unfinished())
				restarted.wake.takes(signed())
				restarted.jobRuns()
				assertEquals("$upkeep step $step", emptyList<String>(), killed.server.calls)
				assertEquals("$upkeep step $step", OLD, restarted.ledger.fcmToken() ?: OLD)
			}
		}
	}

	@Test
	fun `a wake is honored again once a failed check's stop is finished and the user has paired again`() {
		device.tearingDown = true
		process.killSwitch.fireOn(Upkeep.Unverified)
		assertFalse(process.killSwitch.unfinished())
		assertIgnored(signed(), "nothing paired")
		device.tearingDown = false
		ledger.commit(device.commitment("id:again", RelayFixtures.enrollment()))
		assertTrue(process.wake.takes(signed()))
		assertNotNull(device.scheduledMs)
		ReenrollProcess(device).jobRuns()
		assertEquals("id:new1", ReenrollProcess(device).ledger.fcmToken())
	}

	@Test
	fun `every other message is left to the push service`() {
		val push = RelayFixtures.signedBy(RelayFixtures.PUSH_JSON, RelayFixtures.REFERENCE_SCALAR)
		assertFalse(process.wake.takes(push))
		assertNull(device.scheduledMs)
	}

	@Test
	fun `a second wake restarts the one job`() {
		process.wake.takes(signed())
		ledger.reenrollTried(ledger.reenrollRun()!!)
		process.wake.takes(signed(ts = device.now + 1))
		assertEquals(180_000L, device.scheduledMs)
		assertEquals(0L, ledger.reenrollRun()?.tries)
	}

	companion object {
		@JvmStatic
		@Parameterized.Parameters(name = "attested {0}")
		fun servers() = listOf(false, true)
	}
}
