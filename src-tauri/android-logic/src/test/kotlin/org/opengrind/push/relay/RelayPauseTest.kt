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
import org.opengrind.push.RelayBreak
import org.opengrind.push.RelayOutcome
import org.opengrind.push.RelayStop
import org.opengrind.push.relay.FakeServer.Companion.failed
import org.opengrind.push.relay.FakeServer.Companion.ready
import org.opengrind.push.relay.FakeServer.Companion.registering
import org.opengrind.push.relay.FakeServer.Companion.retry
import org.opengrind.push.relay.PairingBench.Companion.DAY
import org.opengrind.push.relay.PairingBench.Companion.PROFILE

class RelayPauseTest {
	private val bench = PairingBench()
	private val ledger = bench.ledger
	private val server = FakeServer(attested = true)
	private val maintenance = RelayMaintenance(ledger, server, settled = { true })

	private fun pairedAndRegistered() {
		bench.pair("relay-a", token = TOKEN)
		ledger.recordRegistered(TOKEN)
	}

	private fun check(): Upkeep = maintenance.check(force = true).also { bench.now += DAY }

	@Test
	fun `a server without STABLE pauses the pairing and keeps everything else`() {
		pairedAndRegistered()
		val enrollment = ledger.enrollment()
		server.lookup = { failed(ServerOutcome.Paused) }
		assertEquals(Upkeep.Paused, maintenance.check(force = false))
		assertTrue(ledger.paused())
		assertEquals("relay-a", ledger.instance())
		assertEquals(enrollment, ledger.enrollment())
		assertEquals(TOKEN, ledger.fcmToken())
		assertNull(ledger.broken())
		assertNull(ledger.unfinishedStop())
		assertEquals(emptySet<RelayRecord>(), ledger.orphanedRecords())
		assertEquals(Upkeep.Done, maintenance.check(force = false))
		assertEquals(listOf("lookup"), server.calls)
	}

	@Test
	fun `the first check the server passes ends the pause`() {
		for (passed in listOf(
			ready(TOKEN),
			registering(),
			failed(ServerOutcome.Gone),
			failed(ServerOutcome.CredentialRejected),
			failed(ServerOutcome.Refused),
		)) {
			pairedAndRegistered()
			ledger.pause()
			server.lookup = { passed }
			check()
			assertFalse("${passed.outcome}", ledger.paused())
		}
	}

	@Test
	fun `a check that proves nothing keeps the pause`() {
		for (kept in listOf(
			retry(),
			failed(ServerOutcome.Paused),
			failed(ServerOutcome.Unverified),
			failed(ServerOutcome.Outdated),
		)) {
			pairedAndRegistered()
			ledger.pause()
			server.lookup = { kept }
			check()
			assertTrue("${kept.outcome}", ledger.paused())
		}
	}

	@Test
	fun `a pause marks only a pairing and ends with it`() {
		ledger.pause()
		assertFalse(ledger.paused())
		pairedAndRegistered()
		ledger.pause()
		assertTrue(ledger.paused())
		bench.pair("relay-b", token = TOKEN)
		assertFalse(ledger.paused())
		ledger.pause()
		ledger.forget()
		assertFalse(ledger.paused())
	}

	@Test
	fun `an endpoint move the paused server can't take pauses the pairing and keeps the move for later`() {
		pairedAndRegistered()
		ledger.endpointChanged("relay-a", RelayFixtures.enrollment(to = "https://up.example.net/next"))
		server.update = { failed(ServerOutcome.Paused) }
		assertEquals(Upkeep.Paused, maintenance.moveEndpoint(FakeWaits()))
		assertTrue(ledger.paused())
		assertEquals(RelayBreak.EndpointChanged, ledger.broken())
	}

	@Test
	fun `a custom server never pauses the pairing`() {
		val custom = FakeServer(attested = false)
		val customMaintenance = RelayMaintenance(ledger, custom, settled = { true })
		pairedAndRegistered()
		custom.check = { failed(ServerOutcome.Paused) }
		assertEquals(Upkeep.Retry, customMaintenance.check(force = true))
		assertFalse(ledger.paused())
		bench.now += DAY
		custom.check = { ServerReply(ServerOutcome.Done) }
		custom.lookup = { failed(ServerOutcome.Paused) }
		customMaintenance.check(force = true)
		assertFalse(ledger.paused())
	}

	@Test
	fun `a paused pairing deletes its tokens at Grindr and keeps the current one for later`() {
		pairedAndRegistered()
		ledger.pause()
		assertTrue(ledger.registrationDue())
		assertEquals(RelayOutcome.Done, bench.registrar.register())
		assertEquals(listOf("unregister $TOKEN $PROFILE"), bench.grindr.calls)
		assertFalse(ledger.registrationDue())
		assertEquals(TOKEN, ledger.fcmToken())
		assertEquals(emptySet<String>(), ledger.registered())
		ledger.retire()
		ledger.resume()
		assertFalse(ledger.registrationDue())
	}

	@Test
	fun `a pause resumed after its delete registers the same token again`() {
		pairedAndRegistered()
		ledger.pause()
		bench.registrar.register()
		ledger.resume()
		assertTrue(ledger.registrationDue())
		assertEquals(RelayOutcome.Done, bench.registrar.register())
		assertEquals(listOf("unregister $TOKEN $PROFILE", "register $TOKEN $PROFILE"), bench.grindr.calls)
		assertEquals(setOf(TOKEN), ledger.registered())
		assertFalse(ledger.registrationDue())
	}

	@Test(timeout = 20_000)
	fun `a pause resumed while its delete waits for the worker leaves the token registered`() {
		val worker = Executors.newSingleThreadExecutor()
		try {
			val sent = CountDownLatch(1)
			val answered = CountDownLatch(1)
			bench.grindr.registerAnswer = {
				sent.countDown()
				answered.await()
				RelayAnswer.Accepted
			}
			bench.pair("relay-a", token = TOKEN)
			worker.execute { bench.registrar.register() }
			assertTrue(sent.await(5, TimeUnit.SECONDS))

			ledger.pause()
			val queued = worker.submit<RelayOutcome> { bench.registrar.register() }
			ledger.resume()
			answered.countDown()
			assertEquals(RelayOutcome.Done, queued.get(5, TimeUnit.SECONDS))
			assertFalse(bench.grindr.calls.any { it.startsWith("unregister") })
			assertEquals(setOf(TOKEN), ledger.registered())
			assertFalse(ledger.paused())
		} finally {
			worker.shutdownNow()
		}
	}

	@Test(timeout = 20_000)
	fun `a registration in flight when the server pauses cannot land after the pause's delete`() {
		val worker = Executors.newSingleThreadExecutor()
		val registered = Collections.synchronizedSet(mutableSetOf<String>())
		try {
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

			server.lookup = { failed(ServerOutcome.Paused) }
			assertEquals(Upkeep.Paused, maintenance.check(force = true))
			val pausing = worker.submit<RelayOutcome> { bench.registrar.register() }
			answered.countDown()
			assertEquals(RelayOutcome.Done, pausing.get(5, TimeUnit.SECONDS))
			assertEquals(emptySet<String>(), registered)
			assertTrue(ledger.paused())
			assertEquals(TOKEN, ledger.fcmToken())
		} finally {
			worker.shutdownNow()
		}
	}

	@Test
	fun `a failed check after a pause stops as usual, ends the pause and is told once`() {
		val killSwitch = RelayKillSwitch(ledger = ledger, shutdown = NoShutdown, server = RelayFixtures.SERVER)
		for ((outcome, stop) in listOf(
			ServerOutcome.Unverified to RelayStop.Unverified,
			ServerOutcome.Outdated to RelayStop.Outdated,
		)) {
			pairedAndRegistered()
			server.lookup = { failed(ServerOutcome.Paused) }
			assertEquals("$stop", Upkeep.Paused, check())
			server.lookup = { failed(outcome) }
			assertTrue("$stop", killSwitch.fireOn(check()))
			assertFalse("$stop", ledger.paused())
			assertNull("$stop", ledger.instance())
			assertEquals(stop, ledger.takeStop())
			assertNull("$stop", ledger.takeStop())
		}
	}

	@Test
	fun `an unenroll the paused server can't take stays queued and is tried again`() {
		pairedAndRegistered()
		ledger.forget()
		val queued = ledger.orphanedRecords()
		assertEquals(1, queued.size)
		server.unenroll = { failed(ServerOutcome.Paused) }
		assertEquals(RelayOutcome.Failed, maintenance.unenrollOrphans())
		assertEquals(queued, ledger.orphanedRecords())
		server.unenroll = { ServerReply(ServerOutcome.Done) }
		assertEquals(RelayOutcome.Done, maintenance.unenrollOrphans())
		assertEquals(emptySet<RelayRecord>(), ledger.orphanedRecords())
	}

	private object NoShutdown : RelayShutdown {
		override fun cancelJobs() = Unit

		override fun unregisterDistributor(instance: String) = Unit

		override fun scheduleOrphanCleanup() = Unit

		override fun leaveRelay() = Unit

		override fun deleteOrphansPromptly() = Unit
	}

	private companion object {
		const val TOKEN = "id:t1"
	}
}
