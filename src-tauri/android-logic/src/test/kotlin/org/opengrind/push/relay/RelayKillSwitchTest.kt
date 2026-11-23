package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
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
	private val killSwitch = RelayKillSwitch(ledger, bench.registrar, LoggingShutdown(log))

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
	}
}
