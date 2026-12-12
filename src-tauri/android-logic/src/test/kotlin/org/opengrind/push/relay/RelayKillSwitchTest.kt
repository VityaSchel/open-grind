package org.opengrind.push.relay

import java.util.Collections
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized
import org.opengrind.push.RelayBreak
import org.opengrind.push.RelayOutcome
import org.opengrind.push.RelayStop
import org.opengrind.push.relay.FakeServer.Companion.failed
import org.opengrind.push.relay.PairingBench.Companion.PROFILE

@RunWith(Parameterized::class)
class RelayKillSwitchTest(private val attested: Boolean) {
	private val bench = PairingBench()
	private val ledger = bench.ledger
	private val server = FakeServer(attested)
	private val maintenance = RelayMaintenance(ledger, server, settled = { true })
	private val log = mutableListOf<String>()
	private val shutdown = LoggingShutdown(log)
	private val killSwitch = RelayKillSwitch(
		ledger = ledger,
		shutdown = shutdown,
		server = RelayFixtures.SERVER,
	)

	init {
		bench.grindr.unregisterAnswer = { token ->
			log += "grindr delete $token"
			RelayAnswer.Accepted
		}
		shutdown.attempt = { bench.registrar.deleteOrphansPromptly(BoundedCalls { it.run() }) { 0L } }
	}

	private fun failedCheck(outcome: ServerOutcome): Upkeep {
		bench.pair("relay-a", token = TOKEN)
		ledger.recordRegistered(TOKEN)
		if (attested) server.lookup = { failed(outcome) } else server.check = { failed(outcome) }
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
				listOf(
					"unregister distributor relay-a",
					"cancel jobs",
					"schedule orphan cleanup",
					"leave relay",
					"attempt",
					"grindr delete $TOKEN",
				),
				log,
			)
			assertNull(ledger.instance())
			assertEquals(emptySet<String>(), ledger.everyToken())
			assertNull(ledger.orphans())
			assertEquals(stop, ledger.takeStop())
		}
	}

	@Test
	fun `a lookup the attested server fails verification on stops Fast Mode and is told once`() {
		val attested = FakeServer(attested = true)
		val checks = RelayMaintenance(ledger, StopGate(attested, killSwitch), settled = killSwitch::settled)
		for ((outcome, upkeep) in listOf(
			ServerOutcome.Unverified to Upkeep.Unverified,
			ServerOutcome.Outdated to Upkeep.Outdated,
		)) {
			pairedAndRegistered()
			attested.lookup = { failed(outcome) }
			log.clear()
			attested.calls.clear()
			val checked = checks.check(force = true)
			assertEquals(upkeep, checked)
			assertTrue(killSwitch.fireOn(checked))
			assertEquals(listOf("lookup"), attested.calls)
			assertEquals(listOf("leave relay", "attempt", "grindr delete $TOKEN"), log.takeLast(3))
			assertNull(ledger.instance())
			assertEquals(emptySet<RelayRecord>(), ledger.orphanedRecords())
			assertEquals(upkeep.stop, ledger.takeStop())
			assertNull(ledger.takeStop())
		}
	}

	@Test
	fun `an update to another push server stops Fast Mode, sends the new server nothing and says so once`() {
		bench.pair("relay-a", token = TOKEN)
		ledger.recordRegistered(TOKEN)
		ledger.queueUnenroll(RelayRecord(RelayFixtures.SMALL_P256DH, RelayFixtures.AUTH))
		val custom = RelayKillSwitch(ledger, shutdown, server = CUSTOM_SERVER)
		val gated = RelayMaintenance(ledger, StopGate(server, custom), settled = custom::settled)

		assertTrue(custom.settled())

		assertEquals(
			listOf(
				"unregister distributor relay-a",
				"cancel jobs",
				"schedule orphan cleanup",
				"leave relay",
				"attempt",
				"grindr delete $TOKEN",
			),
			log,
		)
		assertNull(ledger.instance())
		assertEquals(emptySet<RelayRecord>(), ledger.orphanedRecords())
		assertEquals(RelayOutcome.Done, gated.unenrollOrphans())
		assertEquals(emptyList<String>(), server.calls)
		assertEquals(RelayStop.ServerChanged, ledger.takeStop())
		log.clear()
		assertTrue(custom.settled())
		assertEquals(emptyList<String>(), log)
		assertNull(ledger.takeStop())
	}

	@Test
	fun `a pairing stored before servers were remembered counts as made with push opengrind org`() {
		bench.pair("relay-a", token = TOKEN)
		bench.store.values.remove("server")

		assertTrue(killSwitch.settled())
		assertEquals(emptyList<String>(), log)
		assertEquals("relay-a", ledger.instance())
		assertNull(ledger.takeStop())

		assertTrue(RelayKillSwitch(ledger, shutdown, server = CUSTOM_SERVER).settled())
		assertNull(ledger.instance())
		assertEquals(RelayStop.ServerChanged, ledger.takeStop())
	}

	@Test
	fun `a pairing made with the server of this build stays, with or without a trailing slash`() {
		for (paired in listOf(CUSTOM_SERVER, "$CUSTOM_SERVER/")) {
			bench.pair("relay-a", token = TOKEN)
			bench.store.values["server"] = paired
			assertTrue(RelayKillSwitch(ledger, shutdown, server = CUSTOM_SERVER).settled())
			assertTrue(RelayKillSwitch(ledger, shutdown, server = "$CUSTOM_SERVER/").settled())
			assertEquals(emptyList<String>(), log)
			assertEquals("relay-a", ledger.instance())
			assertNull(ledger.takeStop())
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
				listOf(
					"unregister distributor relay-a",
					"cancel jobs",
					"schedule orphan cleanup",
					"leave relay",
					"attempt",
				),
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
	fun `a verification failure already acted on leaves a pairing made after it alone`() {
		for (outcome in listOf(ServerOutcome.Unverified, ServerOutcome.Outdated)) {
			killSwitch.fireOn(failedCheck(outcome))
			bench.pair("relay-a", token = TOKEN)
			log.clear()
			killSwitch.settled()
			assertEquals(emptyList<String>(), log)
			assertEquals("relay-a", ledger.instance())
		}
	}

	@Test
	fun `a verification failure with nothing paired leaves nothing to resume`() {
		assertTrue(killSwitch.fireOn(Upkeep.Unverified))
		killSwitch.settled()
		assertEquals(emptyList<String>(), log)
		assertNull(ledger.unfinishedStop())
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

	private val failedChecks = listOf(
		Upkeep.Unverified to ServerOutcome.Unverified,
		Upkeep.Outdated to ServerOutcome.Outdated,
	)

	@Test
	fun `a failed check deletes the token at Grindr at once, after everything else stopped`() {
		for ((upkeep, _) in failedChecks) {
			log.clear()
			pairedAndRegistered()
			killSwitch.fireOn(upkeep)
			assertEquals(listOf("leave relay", "attempt", "grindr delete $TOKEN"), log.takeLast(3))
			assertNull(ledger.orphans())
		}
	}

	@Test
	fun `a process killed before the attempt after a failed check leaves the token to the job it already scheduled`() {
		shutdown.attempt = {}
		for ((upkeep, _) in failedChecks) {
			log.clear()
			bench.grindr.calls.clear()
			pairedAndRegistered()
			killSwitch.fireOn(upkeep)
			assertEquals(emptyList<String>(), bench.grindr.calls)
			assertTrue("schedule orphan cleanup" in log)
			assertEquals(setOf(TOKEN), ledger.orphans()?.tokens)

			assertEquals(RelayOutcome.Done, bench.registrar.deleteOrphans())
			assertEquals(listOf("unregister $TOKEN $PROFILE"), bench.grindr.calls)
			assertNull(ledger.orphans())
		}
	}

	@Test
	fun `an unenroll queued before a failed check stays queued and unsent while the server fails it`() {
		val queued = RelayRecord(RelayFixtures.SMALL_P256DH, RelayFixtures.AUTH)
		for ((upkeep, outcome) in failedChecks) {
			ledger.queueUnenroll(queued)
			pairedAndRegistered()
			killSwitch.fireOn(upkeep)
			assertEquals(emptyList<String>(), server.calls)
			server.unenroll = { failed(outcome) }
			repeat(3) {
				assertEquals(RelayOutcome.Done, maintenance.unenrollOrphans())
				assertEquals(setOf(queued), ledger.orphanedRecords())
			}
			server.calls.clear()
		}
	}

	@Test
	fun `an unenroll queued before a failed check is not sent while its stop is unfinished`() {
		val queued = RelayRecord(RelayFixtures.SMALL_P256DH, RelayFixtures.AUTH)
		for ((upkeep, _) in failedChecks) {
			ledger.queueUnenroll(queued)
			pairedAndRegistered()
			ledger.beginStop(upkeep.stop!!)
			val gated = RelayMaintenance(ledger, StopGate(server, killSwitch), settled = killSwitch::settled)
			assertEquals(RelayOutcome.Failed, gated.unenrollOrphans())
			assertEquals(emptyList<String>(), server.calls)
			assertEquals(setOf(queued), ledger.orphanedRecords())
			assertFalse(killSwitch.unfinished())
		}
	}

	@Test
	fun `a failed check during a new setup stops the pairing it would have replaced`() {
		for ((upkeep, _) in failedChecks) {
			log.clear()
			pairedAndRegistered()
			ledger.setSetupInstance("relay-b")
			killSwitch.fireOn(upkeep)
			assertNull(ledger.instance())
			assertEquals("unregister distributor relay-a", log.first())
			assertEquals(upkeep.stop, ledger.takeStop())
		}
	}

	@Test
	fun `a setup that commits while a failed check stops the pairing it replaces is stopped as well and told once`() {
		shutdown.attempt = {}
		for ((upkeep, _) in failedChecks) {
			pairedAndRegistered()
			shutdown.beforeForgetting = { bench.pair("relay-b", token = NEW_TOKEN) }
			assertTrue(killSwitch.fireOn(upkeep))
			assertFalse(killSwitch.unfinished())
			assertNull(ledger.instance())
			assertNull(ledger.relayKey())
			assertNull(ledger.target())
			assertEquals(PROFILE, ledger.orphans()?.profileId)
			assertEquals(setOf(TOKEN, NEW_TOKEN), ledger.orphans()?.tokens)
			assertEquals(emptySet<RelayRecord>(), ledger.orphanedRecords())
			assertEquals(upkeep.stop, ledger.takeStop())
			killSwitch.settled()
			assertNull(ledger.takeStop())
			ledger.dropOrphans()
		}
	}

	@Test
	fun `a failed check stops a pairing that is still moving to a new endpoint`() {
		for ((upkeep, _) in failedChecks) {
			pairedAndRegistered()
			ledger.markBroken(RelayBreak.EndpointChanged, "relay-a")
			assertTrue(killSwitch.fireOn(upkeep))
			assertNull(ledger.instance())
			assertEquals(upkeep.stop, ledger.takeStop())
		}
	}

	private fun pairedAndRegistered() {
		bench.pair("relay-a", token = TOKEN)
		ledger.recordRegistered(TOKEN)
	}

	private val stops = listOf<() -> Boolean>(
		{ killSwitch.fireOn(Upkeep.Unverified) },
		{ killSwitch.fireOn(Upkeep.Outdated) },
	)

	@Test
	fun `a stop with no token left at Grindr attempts nothing`() {
		for (fire in stops) {
			log.clear()
			pairedAndRegistered()
			ledger.recordDeleted(TOKEN)
			assertTrue(fire())
			assertEquals(listOf("unregister distributor relay-a", "cancel jobs", "leave relay"), log)
			assertEquals(emptyList<String>(), bench.grindr.calls)
		}
	}

	@Test(timeout = 20_000)
	fun `a registration in flight when Fast Mode stops cannot land after the delete`() {
		val worker = Executors.newSingleThreadExecutor()
		val waiters = Executors.newCachedThreadPool()
		val registered = Collections.synchronizedSet(mutableSetOf<String>())
		shutdown.attempt = {
			worker.execute { bench.registrar.deleteOrphansPromptly(BoundedCalls(waiters)) { 0L } }
		}
		try {
			for (fire in stops) {
				val sent = CountDownLatch(1)
				val answered = CountDownLatch(1)
				bench.grindr.registerAnswer = { token ->
					sent.countDown()
					answered.await()
					registered.add(token)
					RelayAnswer.Accepted
				}
				bench.grindr.unregisterAnswer = { token ->
					registered.remove(token)
					RelayAnswer.Accepted
				}
				bench.pair("relay-a", token = TOKEN)
				worker.execute { bench.registrar.register() }
				assertTrue(sent.await(5, TimeUnit.SECONDS))

				assertTrue(fire())
				assertNull(ledger.instance())
				answered.countDown()
				worker.submit {}.get(5, TimeUnit.SECONDS)
				assertEquals(emptySet<String>(), registered)
				assertNull(ledger.orphans())
			}
		} finally {
			worker.shutdownNow()
			waiters.shutdownNow()
		}
	}

	private class LoggingShutdown(private val log: MutableList<String>) : RelayShutdown {
		var attempt: () -> Unit = {}
		var beforeForgetting: () -> Unit = {}

		override fun cancelJobs() {
			log += "cancel jobs"
		}

		override fun unregisterDistributor(instance: String) {
			log += "unregister distributor $instance"
			beforeForgetting()
		}

		override fun scheduleOrphanCleanup() {
			log += "schedule orphan cleanup"
		}

		override fun leaveRelay() {
			log += "leave relay"
		}

		override fun deleteOrphansPromptly() {
			log += "attempt"
			attempt()
		}
	}

	companion object {
		private const val TOKEN = "id:t1"
		private const val NEW_TOKEN = "id:t2"
		private const val CUSTOM_SERVER = "https://push.example.net"

		@JvmStatic
		@Parameterized.Parameters(name = "attested {0}")
		fun servers() = listOf(false, true)
	}
}
