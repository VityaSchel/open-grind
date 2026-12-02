package org.opengrind.push.relay

import kotlin.random.Random
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.opengrind.push.relay.ReenrollPlan.Companion.BACKOFF_DOUBLINGS
import org.opengrind.push.relay.ReenrollPlan.Companion.FIRST_BACKOFF_MS
import org.opengrind.push.relay.ReenrollPlan.Companion.FIRST_TRY_MS
import org.opengrind.push.relay.ReenrollPlan.Companion.FIRST_TRY_SPREAD_MS
import org.opengrind.push.relay.ReenrollPlan.Companion.WINDOW_SECONDS

class ReenrollPlanTest {
	private val bench = PairingBench()
	private val ledger = bench.ledger

	private fun plan(random: () -> Double) = ReenrollPlan(ledger, nowSeconds = { bench.now }, random = random)

	private fun run(tries: Long = 0L) = ReenrollRun(number = 1L, since = bench.now, tries = tries)

	@Test
	fun `the first try waits a minute and then up to four more`() {
		assertEquals(FIRST_TRY_MS, plan { 0.0 }.firstTryDelayMs())
		assertEquals(FIRST_TRY_MS + FIRST_TRY_SPREAD_MS / 2, plan { 0.5 }.firstTryDelayMs())
		assertTrue(plan { 0.999_999 }.firstTryDelayMs() < FIRST_TRY_MS + FIRST_TRY_SPREAD_MS)
	}

	@Test
	fun `ten thousand phones woken at once spread their first tries over the whole window`() {
		val phones = 10_000
		val source = Random(20_261_124)
		val plan = plan(source::nextDouble)
		val perSecond = (0 until phones).groupingBy { (plan.firstTryDelayMs() / 1_000).toInt() }.eachCount()
		val seconds = (FIRST_TRY_SPREAD_MS / 1_000).toInt()
		val even = phones.toDouble() / seconds
		assertEquals(phones, perSecond.values.sum())
		assertTrue("tries before a minute", perSecond.keys.min() >= FIRST_TRY_MS / 1_000)
		assertTrue("only ${perSecond.size} of $seconds seconds used", perSecond.size >= seconds * 99 / 100)
		assertTrue("${perSecond.values.max()} tries in one second, $even would be even", perSecond.values.max() <= even * 2)
	}

	@Test
	fun `ten thousand phones refused at once do not come back at once`() {
		val source = Random(20_261_125)
		val plan = plan(source::nextDouble)
		for (askedMs in listOf(null, 30_000L, 600_000L)) {
			for (tries in 0L..3L) {
				val perSecond = (0 until 10_000)
					.groupingBy { (plan.retryDelayMs(run(tries), askedMs)!! / 1_000).toInt() }
					.eachCount()
				assertTrue("$askedMs ms after $tries tries: ${perSecond.values.max()}", perSecond.values.max() <= 800)
			}
		}
	}

	@Test
	fun `each wait doubles up to a half hour and varies by half either way`() {
		for (tries in 0L..20L) {
			val full = FIRST_BACKOFF_MS shl minOf(tries, BACKOFF_DOUBLINGS).toInt()
			assertEquals(full / 2, plan { 0.0 }.retryDelayMs(run(tries), askedMs = null))
			assertEquals(full, plan { 0.5 }.retryDelayMs(run(tries), askedMs = null))
			assertTrue(plan { 0.999_999 }.retryDelayMs(run(tries), askedMs = null)!! < full + full / 2)
		}
		assertEquals(32 * 60_000L, FIRST_BACKOFF_MS shl BACKOFF_DOUBLINGS.toInt())
	}

	@Test
	fun `a try never comes sooner than the server asked`() {
		for (random in listOf(0.0, 0.3, 0.999_999)) {
			for (askedMs in listOf(30_000L, 600_000L)) {
				for (tries in 0L..8L) {
					assertTrue(plan { random }.retryDelayMs(run(tries), askedMs)!! >= askedMs)
				}
			}
		}
		assertEquals(600_000L, plan { 0.0 }.retryDelayMs(run(), askedMs = 600_000L))
		assertEquals(32 * 60_000L, plan { 0.5 }.retryDelayMs(run(tries = 9), askedMs = 600_000L))
	}

	@Test
	fun `tries stop about four hours after the wake`() {
		val source = Random(7)
		val plan = plan(source::nextDouble)
		bench.pair("relay-a")
		ledger.beginReenroll()
		val began = bench.now
		bench.now += plan.firstTryDelayMs() / 1_000
		var tries = 1
		while (true) {
			val run = ledger.reenrollRun()!!
			val delay = plan.retryDelayMs(run, askedMs = null) ?: break
			ledger.reenrollTried(run)
			bench.now += delay / 1_000
			tries += 1
			assertTrue(bench.now <= began + WINDOW_SECONDS)
		}
		assertTrue("$tries tries", tries in 8..25)
		assertTrue("stopped after ${bench.now - began} s", bench.now - began >= WINDOW_SECONDS - 50 * 60)
	}

	@Test
	fun `a run is active for its window only`() {
		val plan = plan { 0.0 }
		assertNull(plan.active())
		bench.pair("relay-a")
		ledger.beginReenroll()
		assertNotNull(plan.active())
		bench.now += WINDOW_SECONDS
		assertNotNull(plan.active())
		bench.now += 1
		assertNull(plan.active())
		assertNull(plan.retryDelayMs(ledger.reenrollRun()!!, askedMs = null))
	}

	@Test
	fun `a run belongs to its pairing and only its own end ends it`() {
		ledger.beginReenroll()
		assertNull(ledger.reenrollRun())
		bench.pair("relay-a")
		ledger.beginReenroll()
		val first = ledger.reenrollRun()!!
		ledger.reenrollTried(first)
		assertEquals(1L, ledger.reenrollRun()?.tries)
		ledger.beginReenroll()
		val second = ledger.reenrollRun()!!
		assertEquals(0L, second.tries)
		ledger.reenrollTried(first)
		assertEquals(0L, ledger.reenrollRun()?.tries)
		assertFalse(ledger.endReenroll(first))
		assertEquals(second, ledger.reenrollRun())
		assertTrue(ledger.endReenroll(second))
		assertNull(ledger.reenrollRun())
		ledger.beginReenroll()
		assertTrue(ledger.reenrollRun()!!.number > second.number)
		bench.pair("relay-b")
		assertNull(ledger.reenrollRun())
		ledger.beginReenroll()
		ledger.forget()
		assertNull(ledger.reenrollRun())
	}

	@Test
	fun `looking a signature up does not remember it`() {
		bench.pair("relay-a")
		assertFalse(ledger.seen("aa"))
		assertFalse(ledger.seen("aa"))
		assertFalse(ledger.seenBefore("aa"))
		assertTrue(ledger.seen("aa"))
	}
}
