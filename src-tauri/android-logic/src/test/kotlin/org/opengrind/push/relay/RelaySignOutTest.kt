package org.opengrind.push.relay

import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized
import org.opengrind.push.RelayOutcome
import org.opengrind.push.RelayStop
import org.opengrind.push.relay.PairingBench.Companion.OTHER_PROFILE
import org.opengrind.push.relay.PairingBench.Companion.PROFILE

@RunWith(Parameterized::class)
class RelaySignOutTest(private val stop: RelayStop) {
	private val bench = PairingBench()
	private val ledger = bench.ledger
	private val grindr = bench.grindr
	private val registrar = bench.registrar
	private val worker = Executors.newSingleThreadExecutor()
	private val queuedCalls = BoundedCalls(worker)
	private val released = CountDownLatch(1)

	@Volatile
	private var signedInAs: String? = PROFILE

	init {
		grindr.unregisterAnswer = { answerOnline() }
	}

	@After
	fun release() {
		released.countDown()
		worker.shutdownNow()
	}

	private fun answerOnline() = if (signedInAs == PROFILE) RelayAnswer.Accepted else RelayAnswer.AccountChanged

	private fun stopped(token: String) {
		bench.pair("relay-a", token = token)
		ledger.recordRegistered(token)
		ledger.forget(stop)
	}

	private fun teardown(limitMs: Long = 5_000): RelayOutcome? = queuedCalls.within(limitMs, registrar::unregisterAll)

	private fun drain() {
		released.countDown()
		worker.submit {}.get(5, TimeUnit.SECONDS)
	}

	@Test
	fun `signing out deletes a stopped token first although nothing is paired any more`() {
		stopped(STOPPED)
		assertNull(ledger.instance())
		assertEquals(RelayOutcome.Done, teardown())
		assertEquals(listOf("unregister $STOPPED $PROFILE"), grindr.calls)
		ledger.dropOrphans()
		assertEquals(emptyList<Int>(), bench.dropped)
	}

	@Test
	fun `a stopped token goes before the tokens of a pairing made since`() {
		stopped(STOPPED)
		bench.pair("relay-a", token = PAIRED)
		ledger.recordRegistered(PAIRED)
		assertEquals(RelayOutcome.Done, teardown())
		assertEquals(listOf("unregister $STOPPED $PROFILE", "unregister $PAIRED $PROFILE"), grindr.calls)
	}

	@Test
	fun `signing out offline drops the token and says how many stay at Grindr`() {
		stopped(STOPPED)
		grindr.unregisterAnswer = { RelayAnswer.Retryable }
		assertEquals(RelayOutcome.Failed, teardown())
		assertEquals(setOf(STOPPED), ledger.orphans()?.tokens)
		signedInAs = null
		ledger.dropOrphans()
		assertNull(ledger.orphans())
		assertEquals(setOf("stop"), bench.store.keys)
		assertEquals(listOf(1), bench.dropped)
	}

	@Test
	fun `a session lost before signing out counts the tokens it leaves at Grindr`() {
		for (deletion in listOf<() -> RelayOutcome>(
			registrar::unregisterAll,
			registrar::deleteOrphans,
			{ registrar.deleteOrphansPromptly(BoundedCalls { it.run() }) { 0L } },
		)) {
			bench.dropped.clear()
			stopped(STOPPED)
			stopped(PAIRED)
			signedInAs = null
			assertEquals(RelayOutcome.Done, deletion())
			assertNull(ledger.orphans())
			assertEquals(listOf(2), bench.dropped)
			signedInAs = PROFILE
		}
	}

	@Test
	fun `forgetting another account's pairing counts the orphans it replaces`() {
		stopped(STOPPED)
		bench.pair("relay-a", token = OTHER, profileId = OTHER_PROFILE)
		ledger.recordRegistered(OTHER)
		ledger.forget()
		assertEquals(listOf(1), bench.dropped)
		assertEquals(OTHER_PROFILE, ledger.orphans()?.profileId)
		assertEquals(setOf(OTHER), ledger.orphans()?.tokens)
	}

	@Test
	fun `forgetting the same account's pairing keeps its earlier orphans`() {
		stopped(STOPPED)
		bench.pair("relay-a", token = PAIRED)
		ledger.recordRegistered(PAIRED)
		ledger.forget()
		assertEquals(emptyList<Int>(), bench.dropped)
		assertEquals(setOf(STOPPED, PAIRED), ledger.orphans()?.tokens)
	}

	@Test
	fun `a sign-out that failed leaves the token to the job, which then deletes it`() {
		stopped(STOPPED)
		grindr.unregisterAnswer = { RelayAnswer.Retryable }
		assertEquals(RelayOutcome.Failed, teardown())
		grindr.unregisterAnswer = { answerOnline() }
		assertEquals(RelayOutcome.Done, registrar.deleteOrphans())
		assertNull(ledger.orphans())
	}

	@Test
	fun `nothing is registered once a pairing is being torn down`() {
		bench.pair("relay-a", token = PAIRED)
		ledger.recordRegistered(PAIRED)
		ledger.retire()
		assertEquals(RelayOutcome.Done, teardown())
		ledger.acceptResync("relay-a", ts = bench.now + 1, fcmToken = OTHER)
		assertEquals(RelayOutcome.Done, registrar.register())
		assertEquals(listOf("unregister $PAIRED $PROFILE"), grindr.calls)
	}

	@Test(timeout = 20_000)
	fun `a delete Grindr never answers does not hold sign-out up`() {
		stopped(STOPPED)
		grindr.unregisterAnswer = {
			released.await()
			RelayAnswer.AccountChanged
		}
		assertNull(teardown(limitMs = 50))
		signedInAs = null
		drain()
		assertNull(ledger.orphans())
	}

	@Test(timeout = 20_000)
	fun `work already queued does not hold sign-out up, and the late teardown never touches the next account`() {
		worker.execute { released.await() }
		bench.pair("relay-a", token = PAIRED)
		ledger.recordRegistered(PAIRED)
		assertNull(teardown(limitMs = 50))

		ledger.forget()
		ledger.dropOrphans()
		signedInAs = OTHER_PROFILE
		bench.pair("relay-a", token = OTHER, profileId = OTHER_PROFILE)
		ledger.recordRegistered(OTHER)
		grindr.unregisterAnswer = { RelayAnswer.Accepted }

		drain()
		assertEquals(emptyList<String>(), grindr.calls)
		assertEquals(setOf(OTHER), ledger.registered())
		assertNull(ledger.broken())
	}

	@Test(timeout = 20_000)
	fun `a registration answered after another account paired changes nothing of its pairing`() {
		for (answer in listOf(RelayAnswer.Accepted, RelayAnswer.AccountChanged)) {
			val started = CountDownLatch(1)
			val answered = CountDownLatch(1)
			grindr.calls.clear()
			grindr.registerAnswer = {
				started.countDown()
				answered.await()
				answer
			}
			bench.pair("relay-a", token = PAIRED)
			val late = worker.submit(registrar::register)
			assertTrue(started.await(5, TimeUnit.SECONDS))

			ledger.forget()
			ledger.dropOrphans()
			signedInAs = OTHER_PROFILE
			bench.pair("relay-a", token = OTHER_OLD, profileId = OTHER_PROFILE)
			ledger.recordRegistered(OTHER_OLD)
			ledger.acceptResync("relay-a", ts = bench.now + 1, fcmToken = OTHER)

			answered.countDown()
			late.get(5, TimeUnit.SECONDS)
			assertEquals(listOf("register $PAIRED $PROFILE"), grindr.calls)
			assertEquals(setOf(OTHER_OLD), ledger.pendingDelete())
			assertNull(ledger.broken())
			ledger.forget()
			ledger.dropOrphans()
		}
	}

	@Test(timeout = 20_000)
	fun `a delete answered after another account paired changes nothing of its pairing`() {
		for (answer in listOf(RelayAnswer.Accepted, RelayAnswer.AccountChanged)) {
			val started = CountDownLatch(1)
			val answered = CountDownLatch(1)
			grindr.unregisterAnswer = {
				started.countDown()
				answered.await()
				answer
			}
			bench.pair("relay-a", token = SHARED)
			ledger.recordRegistered(SHARED)
			val late = worker.submit(registrar::unregisterAll)
			assertTrue(started.await(5, TimeUnit.SECONDS))

			ledger.forget()
			ledger.dropOrphans()
			bench.pair("relay-a", token = SHARED, profileId = OTHER_PROFILE)
			ledger.recordRegistered(SHARED)

			answered.countDown()
			late.get(5, TimeUnit.SECONDS)
			assertEquals(setOf(SHARED), ledger.registered())
			assertEquals(setOf(SHARED), ledger.everyToken())
			assertNull(ledger.broken())
			ledger.forget()
			ledger.dropOrphans()
		}
	}

	companion object {
		private const val STOPPED = "id:stopped"
		private const val PAIRED = "id:paired"
		private const val OTHER = "id:other"
		private const val OTHER_OLD = "id:other-old"
		private const val SHARED = "id:shared"

		@JvmStatic
		@Parameterized.Parameters(name = "{0}")
		fun stops() = RelayStop.entries
	}
}
