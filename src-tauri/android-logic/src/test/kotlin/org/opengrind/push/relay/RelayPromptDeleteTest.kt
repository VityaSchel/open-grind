package org.opengrind.push.relay

import java.util.concurrent.CountDownLatch
import java.util.concurrent.CyclicBarrier
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.opengrind.push.RelayOutcome
import org.opengrind.push.RelayStop
import org.opengrind.push.relay.PairingBench.Companion.OTHER_PROFILE
import org.opengrind.push.relay.PairingBench.Companion.PROFILE
import org.opengrind.push.relay.RelayRegistrar.Companion.PROMPT_LIMIT_MS

class RelayPromptDeleteTest {
	private val bench = PairingBench()
	private val ledger = bench.ledger
	private val grindr = bench.grindr
	private val registrar = bench.registrar
	private val threads = Executors.newCachedThreadPool()
	private val calls = BoundedCalls(threads)
	private var clock = 1_000L

	@After
	fun stop() {
		threads.shutdownNow()
	}

	private fun attempt() = registrar.deleteOrphansPromptly(calls) { clock }

	private fun orphan(vararg tokens: String, profileId: String = PROFILE) {
		for (token in tokens) {
			bench.pair("relay-a", token = token, profileId = profileId)
			ledger.recordRegistered(token)
		}
		ledger.forget(RelayStop.Unverified)
	}

	@Test
	fun `a delete Grindr accepts clears the orphan and leaves the job nothing to do`() {
		orphan(FIRST, SECOND)
		assertEquals(RelayOutcome.Done, attempt())
		assertNull(ledger.orphans())
		assertEquals(setOf("unregister $FIRST $PROFILE", "unregister $SECOND $PROFILE"), grindr.calls.toSet())
		grindr.calls.clear()
		assertEquals(RelayOutcome.Done, registrar.deleteOrphans())
		assertEquals(emptyList<String>(), grindr.calls)
	}

	@Test
	fun `a delete that fails or throws is left for the job`() {
		for (failing in listOf<(String) -> RelayAnswer>({ RelayAnswer.Retryable }, { error("no library") })) {
			orphan(FIRST)
			grindr.unregisterAnswer = failing
			assertEquals(RelayOutcome.Failed, attempt())
			assertEquals(setOf(FIRST), ledger.orphans()?.tokens)
			grindr.unregisterAnswer = { RelayAnswer.Accepted }
			assertEquals(RelayOutcome.Done, registrar.deleteOrphans())
			assertNull(ledger.orphans())
		}
	}

	@Test(timeout = 20_000)
	fun `a delete that outlives the limit is left for the job and its late answer changes nothing`() {
		orphan(FIRST)
		val answered = CountDownLatch(1)
		val finished = CountDownLatch(1)
		grindr.unregisterAnswer = {
			answered.await()
			finished.countDown()
			RelayAnswer.Accepted
		}
		clock = 0
		var ticks = 0
		val almostOver = registrar.deleteOrphansPromptly(calls) {
			ticks += 1
			if (ticks == 1) 0L else PROMPT_LIMIT_MS - 50
		}
		assertEquals(RelayOutcome.Failed, almostOver)
		assertEquals(setOf(FIRST), ledger.orphans()?.tokens)

		answered.countDown()
		assertTrue(finished.await(5, TimeUnit.SECONDS))
		assertEquals(setOf(FIRST), ledger.orphans()?.tokens)

		grindr.unregisterAnswer = { RelayAnswer.Accepted }
		assertEquals(RelayOutcome.Done, registrar.deleteOrphans())
		assertNull(ledger.orphans())
	}

	@Test
	fun `every token shares one limit and none is tried once it is over`() {
		orphan(FIRST, SECOND)
		grindr.unregisterAnswer = {
			clock += PROMPT_LIMIT_MS
			RelayAnswer.Accepted
		}
		val sameThread = BoundedCalls { it.run() }
		assertEquals(RelayOutcome.Failed, registrar.deleteOrphansPromptly(sameThread) { clock })
		assertEquals(1, grindr.calls.size)
		assertEquals(1, ledger.orphans()?.tokens?.size)
	}

	@Test(timeout = 20_000)
	fun `a hung delete never blocks the next attempt`() {
		orphan(FIRST)
		val hung = CountDownLatch(1)
		grindr.unregisterAnswer = {
			hung.await()
			RelayAnswer.Accepted
		}
		var ticks = 0
		registrar.deleteOrphansPromptly(calls) {
			ticks += 1
			if (ticks == 1) 0L else PROMPT_LIMIT_MS - 50
		}
		grindr.unregisterAnswer = { RelayAnswer.Accepted }
		assertEquals(RelayOutcome.Done, attempt())
		assertNull(ledger.orphans())
		hung.countDown()
	}

	@Test
	fun `a job overlapping the attempt deletes the same token twice without harm`() {
		for (answers in listOf(
			listOf(RelayAnswer.Accepted, RelayAnswer.Accepted),
			listOf(RelayAnswer.Retryable, RelayAnswer.Accepted),
			listOf(RelayAnswer.Accepted, RelayAnswer.Retryable),
		)) {
			orphan(FIRST)
			grindr.calls.clear()
			var depth = 0
			grindr.unregisterAnswer = {
				depth += 1
				if (depth == 1) {
					registrar.deleteOrphans()
					answers[0]
				} else {
					answers[1]
				}
			}
			attempt()
			assertEquals(listOf("unregister $FIRST $PROFILE", "unregister $FIRST $PROFILE"), grindr.calls)
			assertNull(ledger.orphans())
		}
	}

	@Test(timeout = 20_000)
	fun `the attempt and the job may be in flight on two threads`() {
		repeat(50) {
			orphan(FIRST)
			val bothInFlight = CyclicBarrier(2)
			grindr.unregisterAnswer = {
				bothInFlight.await(5, TimeUnit.SECONDS)
				RelayAnswer.Accepted
			}
			val runs = listOf(
				threads.submit<RelayOutcome> { attempt() },
				threads.submit<RelayOutcome> { registrar.deleteOrphans() },
			)
			assertEquals(listOf(RelayOutcome.Done, RelayOutcome.Done), runs.map { it.get(10, TimeUnit.SECONDS) })
			assertNull(ledger.orphans())
		}
	}

	@Test
	fun `signing out during the attempt stops it before the next token`() {
		orphan(FIRST, SECOND)
		grindr.unregisterAnswer = {
			ledger.dropOrphans()
			RelayAnswer.Accepted
		}
		attempt()
		assertEquals(1, grindr.calls.size)
		assertNull(ledger.orphans())
	}

	@Test
	fun `a delete answered after another account signed in clears none of its tokens`() {
		orphan(FIRST, SECOND)
		grindr.unregisterAnswer = { token ->
			ledger.dropOrphans()
			orphan(token, profileId = OTHER_PROFILE)
			RelayAnswer.Accepted
		}
		attempt()
		assertEquals(1, grindr.calls.size)
		assertTrue(grindr.calls.single().endsWith(" $PROFILE"))
		assertEquals(OTHER_PROFILE, ledger.orphans()?.profileId)
		assertEquals(1, ledger.orphans()?.tokens?.size)
	}

	@Test
	fun `a token another account registered during the attempt is never deleted`() {
		orphan(FIRST, SECOND)
		var taken: String? = null
		grindr.unregisterAnswer = { token ->
			taken = listOf(FIRST, SECOND).single { it != token }
			bench.pair("relay-b", token = taken!!, profileId = OTHER_PROFILE)
			ledger.recordRegistered(taken!!)
			RelayAnswer.Accepted
		}
		attempt()
		assertEquals(1, grindr.calls.size)
		assertFalse(grindr.calls.any { it.contains(taken!!) })
		assertEquals(setOf(taken), ledger.registered())
		assertNull(ledger.orphans())
	}

	@Test
	fun `an account change Grindr's client refuses drops only the account it was deleting for`() {
		orphan(FIRST)
		grindr.unregisterAnswer = { RelayAnswer.AccountChanged }
		attempt()
		assertNull(ledger.orphans())

		orphan(FIRST)
		grindr.unregisterAnswer = {
			ledger.dropOrphans()
			orphan(SECOND, profileId = OTHER_PROFILE)
			RelayAnswer.AccountChanged
		}
		attempt()
		assertEquals(OTHER_PROFILE, ledger.orphans()?.profileId)
		assertEquals(setOf(SECOND), ledger.orphans()?.tokens)
	}

	private companion object {
		const val FIRST = "id:t1"
		const val SECOND = "id:t2"
	}
}
