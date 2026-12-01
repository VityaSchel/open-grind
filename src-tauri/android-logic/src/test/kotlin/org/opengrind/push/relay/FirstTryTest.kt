package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.opengrind.push.relay.FakeServer.Companion.retry
import org.opengrind.push.relay.PairingBench.Companion.DAY

class FirstTryTest {
	private val device = ReenrollDevice(attested = true)
	private val server = device.server
	private val process = ReenrollProcess(device)
	private val ledger = process.ledger

	private fun lost(): ReenrollRun {
		process.flow.recordGone(spread = true)
		return ledger.reenrollRun()!!
	}

	private fun assertEnrolled() {
		device.drain()
		assertEquals("id:new1", ledger.fcmToken())
		assertNull(ledger.reenrollRun())
	}

	@Test
	fun `the first try after a lost record waits one to five minutes`() {
		for ((random, delayMs) in listOf(0.0 to 60_000L, 0.5 to 180_000L, 0.999_999 to 299_999L)) {
			val steps = mutableListOf<Long>()
			val plan = ReenrollPlan(ledger, nowSeconds = { device.now }, random = { random })
			val flow = ReenrollFlow(ledger, plan, Recorded(steps), attested = { true }) { throw AssertionError("tried") }
			flow.recordGone(spread = true)
			assertEquals(listOf(delayMs), steps)
			ledger.endReenroll(ledger.reenrollRun()!!)
		}
	}

	@Test
	fun `a record reported lost again neither replaces nor skips the first try`() {
		val run = lost()
		assertEquals(180_000L, device.scheduledMs)
		device.scheduledMs = 1L
		device.now += 299
		assertEquals(run, lost())
		assertEquals(1L, device.scheduledMs)
		assertEquals(emptyList<String>(), server.calls)
		device.now += 1
		process.flow.recordGone(spread = true)
		assertEnrolled()
	}

	@Test
	fun `a record reported lost after the first try is tried at once as before`() {
		lost()
		server.answer = { if (it == "enroll") retry() else null }
		process.jobRuns()
		assertEquals(2L, lost().tries)
		assertEquals(2, server.calls.count { it == "enroll" })
	}

	@Test
	fun `a wake's own wait is kept too`() {
		process.flow.woken()
		device.scheduledMs = 1L
		process.flow.recordGone(spread = true)
		assertEquals(1L, device.scheduledMs)
		assertEquals(emptyList<String>(), server.calls)
	}

	@Test
	fun `a clock set back does not hold the first try up`() {
		lost()
		device.now -= DAY
		process.flow.recordGone(spread = true)
		assertEnrolled()
	}

	@Test
	fun `opening the app after a restart enrolls at once`() {
		process.appOpens()
		assertEquals(listOf("check", "lookup", "lookup", "check", "enroll", "confirm"), server.calls)
		assertNull(device.scheduledMs)
		assertEnrolled()
	}

	@Test
	fun `opening the app while the hourly check's first try waits enrolls at once`() {
		process.hourlyCheck()
		assertEquals(180_000L, device.scheduledMs)
		device.now += 30
		process.appOpens()
		assertNull(device.scheduledMs)
		assertEnrolled()
	}

	@Test
	fun `opening the app over and over while enrollment is closed tries once per fifteen minutes`() {
		process.hourlyCheck()
		server.answer = { if (it == "enroll") retry(afterMs = 30_000) else null }
		repeat(60 * 60) {
			process.appOpens()
			device.now += 1
		}
		assertEquals(4, server.calls.count { it == "enroll" })
	}

	@Test
	fun `opening the app leaves a run that has been tried to its own job`() {
		lost()
		server.answer = { if (it == "enroll") retry() else null }
		process.jobRuns()
		val run = ledger.reenrollRun()
		process.flow.opened(Upkeep.Done)
		assertEquals(run, ledger.reenrollRun())
		assertEquals(1, server.calls.count { it == "enroll" })
	}

	@Test
	fun `opening the app with no record lost begins nothing`() {
		for (upkeep in Upkeep.entries - Upkeep.Gone) {
			process.flow.opened(upkeep)
			assertNull(ledger.reenrollRun())
			assertEquals(emptyList<String>(), server.calls)
		}
	}

	@Test
	fun `opening the app leaves the wait after a custom server's wake alone`() {
		val custom = ReenrollDevice(attested = false)
		val process = ReenrollProcess(custom)
		process.flow.woken()
		process.flow.opened(Upkeep.Done)
		assertEquals(180_000L, custom.scheduledMs)
		assertEquals(emptyList<String>(), custom.server.calls)
	}

	@Test
	fun `a record lost by an endpoint move is enrolled at once`() {
		process.flow.recordGone(spread = false)
		assertEnrolled()
	}

	@Test
	fun `a custom server's first try still waits for nothing`() {
		val custom = ReenrollDevice(attested = false)
		ReenrollProcess(custom).flow.recordGone(spread = true)
		assertEquals(listOf("lookup", "check", "enroll", "confirm"), custom.server.calls)
		assertNull(custom.scheduledMs)
	}

	private class Recorded(private val delays: MutableList<Long>) : ReenrollSteps {
		override fun schedule(delayMs: Long) {
			delays += delayMs
		}

		override fun cancel() = Unit

		override fun register() = Unit

		override fun cleanUpOrphans() = Unit

		override fun stop(upkeep: Upkeep) = Unit
	}
}
