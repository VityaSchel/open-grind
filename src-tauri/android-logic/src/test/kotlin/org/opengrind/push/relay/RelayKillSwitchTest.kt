package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.opengrind.push.MemoryPreferences
import org.opengrind.push.RelayBreak
import org.opengrind.push.RelayOutcome
import org.opengrind.push.RelayStop
import org.opengrind.push.relay.FakeServer.Companion.failed
import org.opengrind.push.relay.PairingBench.Companion.PROFILE

class RelayKillSwitchTest {
	private val bench = PairingBench()
	private val ledger = bench.ledger
	private val server = FakeServer()
	private val maintenance = RelayMaintenance(ledger, server)
	private val log = mutableListOf<String>()
	private val alarms = RelayAlarmLog(MemoryPreferences())
	private val killSwitch = RelayKillSwitch(
		ledger = ledger,
		registrar = bench.registrar,
		shutdown = LoggingShutdown(log),
		alarms = alarms,
		nowSeconds = { bench.now },
	)

	init {
		bench.grindr.unregisterAnswer = { token ->
			log += "grindr delete $token"
			RelayAnswer.Accepted
		}
	}

	private fun failedCheck(outcome: ServerOutcome): Upkeep {
		bench.pair("relay-a", token = TOKEN)
		ledger.recordRegistered(TOKEN)
		server.check = { failed(outcome) }
		return maintenance.check(force = true).also {
			log.clear()
			server.calls.clear()
		}
	}

	@Test
	fun `both verification failures stop Fast Mode fully and keep their reason for the toast`() {
		for ((outcome, stop) in listOf(
			ServerOutcome.Unverified to RelayStop.Unverified,
			ServerOutcome.Outdated to RelayStop.Outdated,
		)) {
			assertTrue(killSwitch.fireOn(failedCheck(outcome)))
			assertEquals(
				listOf("cancel jobs", "grindr delete $TOKEN", "unregister distributor relay-a", "leave relay"),
				log,
			)
			assertNull(ledger.instance())
			assertEquals(emptySet<String>(), ledger.everyToken())
			assertEquals(stop, ledger.takeStop())
		}
	}

	@Test
	fun `neither verification failure sends the server anything, now or from the orphan job`() {
		for (outcome in listOf(ServerOutcome.Unverified, ServerOutcome.Outdated)) {
			killSwitch.fireOn(failedCheck(outcome))
			assertEquals(emptySet<RelayRecord>(), ledger.orphanedRecords())
			assertEquals(RelayOutcome.Done, maintenance.unenrollOrphans())
			assertEquals(emptyList<String>(), server.calls)
		}
	}

	@Test
	fun `a Grindr delete that fails leaves the token for the orphan job and still stops Fast Mode`() {
		for (outcome in listOf(ServerOutcome.Unverified, ServerOutcome.Outdated)) {
			val upkeep = failedCheck(outcome)
			bench.grindr.unregisterAnswer = { RelayAnswer.Retryable }
			assertTrue(killSwitch.fireOn(upkeep))
			assertEquals(
				listOf("cancel jobs", "unregister distributor relay-a", "schedule orphan cleanup", "leave relay"),
				log,
			)
			assertEquals(setOf(TOKEN), ledger.orphans()?.tokens)
			assertEquals(PROFILE, ledger.orphans()?.profileId)
			assertNull(ledger.instance())
			ledger.dropOrphans()
			ledger.takeStop()
		}
	}

	@Test
	fun `a healthy or retried upkeep leaves the pairing alone`() {
		bench.pair("relay-a", token = TOKEN)
		for (upkeep in listOf(Upkeep.Done, Upkeep.Retry)) {
			assertFalse(killSwitch.fireOn(upkeep))
		}
		assertEquals(emptyList<String>(), log)
		assertEquals("relay-a", ledger.instance())
		assertNull(ledger.takeStop())
	}

	private fun alarmJson(ts: Long) = """{"type":"alarm","ts":$ts,"reason":"$REASON"}"""

	private fun signedAlarm(ts: Long = bench.now) = RelayFixtures.signedBy(alarmJson(ts), RelayFixtures.REFERENCE_SCALAR)

	private fun pairedAndRegistered() {
		bench.pair("relay-a", token = TOKEN)
		ledger.recordRegistered(TOKEN)
	}

	@Test
	fun `a fresh alarm signed by the pinned key stops Fast Mode and records it`() {
		pairedAndRegistered()
		assertTrue(killSwitch.fireOn(signedAlarm()))
		assertEquals(
			listOf("cancel jobs", "unregister distributor relay-a", "schedule orphan cleanup", "leave relay"),
			log,
		)
		assertNull(ledger.instance())
		assertEquals(RelayStop.Alarm, ledger.takeStop())
		assertEquals(AlarmRecord(REASON, ts = bench.now, received = bench.now), alarms.latest())
	}

	@Test
	fun `an alarm leaves the Grindr delete to the orphan job and sends the server nothing`() {
		pairedAndRegistered()
		killSwitch.fireOn(signedAlarm())
		assertEquals(emptyList<String>(), bench.grindr.calls)
		assertEquals(setOf(TOKEN), ledger.orphans()?.tokens)
		assertEquals(emptySet<RelayRecord>(), ledger.orphanedRecords())

		assertEquals(RelayOutcome.Done, bench.registrar.deleteOrphans())
		assertEquals(listOf("unregister $TOKEN $PROFILE"), bench.grindr.calls)
		assertEquals(RelayOutcome.Done, maintenance.unenrollOrphans())
		assertEquals(emptyList<String>(), server.calls)
	}

	@Test
	fun `an unsigned, foreign, stale or replayed alarm is ignored silently`() {
		val unsigned = RelayFixtures.unsigned(alarmJson(bench.now))
		val replayed = signedAlarm()
		for ((key, envelope) in listOf(
			RelayFixtures.REFERENCE_PUBLIC to unsigned,
			RelayFixtures.SMALL_PUBLIC to signedAlarm(),
			RelayFixtures.REFERENCE_PUBLIC to signedAlarm(ts = bench.now - 3601),
			RelayFixtures.REFERENCE_PUBLIC to signedAlarm(ts = bench.now + 3601),
			RelayFixtures.REFERENCE_PUBLIC to replayed,
		)) {
			bench.pair("relay-a", key = key, token = TOKEN)
			if (envelope === replayed) ledger.seenBefore(replayed.signatureHex())
			assertTrue(killSwitch.fireOn(envelope))
			assertEquals("relay-a", ledger.instance())
		}
		assertEquals(emptyList<String>(), log)
		assertNull(alarms.latest())
		assertNull(ledger.takeStop())
	}

	@Test
	fun `an alarm with no committed pairing is ignored`() {
		assertTrue(killSwitch.fireOn(signedAlarm()))
		assertEquals(emptyList<String>(), log)
		assertNull(alarms.latest())
	}

	@Test
	fun `an alarm stops a pairing that is still moving to a new endpoint`() {
		pairedAndRegistered()
		ledger.markBroken(RelayBreak.EndpointChanged, "relay-a")
		assertTrue(killSwitch.fireOn(signedAlarm()))
		assertNull(ledger.instance())
		assertEquals(RelayStop.Alarm, ledger.takeStop())
	}

	@Test
	fun `messages other than an alarm are left to the push service`() {
		pairedAndRegistered()
		val push = RelayFixtures.signedBy(RelayFixtures.PUSH_JSON, RelayFixtures.REFERENCE_SCALAR)
		assertFalse(killSwitch.fireOn(push))
		assertEquals("relay-a", ledger.instance())
		assertEquals(emptyList<String>(), log)
	}

	private class LoggingShutdown(private val log: MutableList<String>) : RelayShutdown {
		override fun cancelJobs() {
			log += "cancel jobs"
		}

		override fun unregisterDistributor(instance: String) {
			log += "unregister distributor $instance"
		}

		override fun scheduleOrphanCleanup() {
			log += "schedule orphan cleanup"
		}

		override fun leaveRelay() {
			log += "leave relay"
		}
	}

	private companion object {
		const val TOKEN = "id:t1"
		const val REASON = "provider:unknown-digest"
	}
}
