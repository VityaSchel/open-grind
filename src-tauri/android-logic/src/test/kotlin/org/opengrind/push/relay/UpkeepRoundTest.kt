package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized
import org.opengrind.push.relay.FakeServer.Companion.failed
import org.opengrind.push.relay.FakeServer.Companion.ready
import org.opengrind.push.relay.FakeServer.Companion.retry
import org.opengrind.push.relay.ReenrollDevice.Companion.OLD

@RunWith(Parameterized::class)
class UpkeepRoundTest(private val attested: Boolean) {
	private val record = RelayFixtures.enrollment().record
	private val next = RelayFixtures.enrollment(to = "https://up.example.net/next")
	private val firstCall = if (attested) "lookup" else "check"
	private val rounds = listOf<ReenrollProcess.() -> Upkeep>({ hourlyCheck() }, { appOpens() })
	private val failures = listOf(
		ServerOutcome.Unverified to Upkeep.Unverified,
		ServerOutcome.Outdated to Upkeep.Outdated,
	)

	private fun serving() = ReenrollDevice(attested).apply { server.records[record] = OLD }

	private fun assertStopped(device: ReenrollDevice, process: ReenrollProcess, upkeep: Upkeep) {
		assertNull(process.ledger.instance())
		assertFalse(process.killSwitch.unfinished())
		assertEquals(emptyMap<String, String>(), device.grindr.live)
		assertEquals(emptySet<RelayRecord>(), process.ledger.orphanedRecords())
		assertEquals(upkeep.stop, process.ledger.takeStop())
		assertNull(process.ledger.takeStop())
		assertNull(device.scheduledMs)
		assertFalse(device.grindr.calls.any { it.startsWith("register") })
	}

	@Test
	fun `a check that fails verification stops Fast Mode and tells it once`() {
		for (round in rounds) {
			for ((outcome, upkeep) in failures) {
				for (call in setOf(firstCall, "lookup")) {
					val device = serving().apply { tearingDown = true }
					val process = ReenrollProcess(device)
					device.server.answer = { if (it == call) failed(outcome) else null }
					assertEquals(upkeep, process.round())
					assertEquals(call, device.server.calls.last())
					assertStopped(device, process, upkeep)
				}
			}
		}
	}

	@Test
	fun `a move that fails verification stops Fast Mode without a check of the server`() {
		for (round in rounds) {
			for ((outcome, upkeep) in failures) {
				val device = serving().apply { tearingDown = true }
				val process = ReenrollProcess(device)
				process.ledger.endpointChanged("relay-a", next)
				device.server.answer = { if (it == "update") failed(outcome) else null }
				assertEquals(upkeep, process.round())
				assertEquals(listOf("update"), device.server.calls)
				assertStopped(device, process, upkeep)
			}
		}
	}

	private class Steps(
		override val ledger: RelayLedger,
		override val killSwitch: RelayKillSwitch,
		private val moved: Upkeep = Upkeep.Done,
		private val checked: Upkeep = Upkeep.Done,
		private val settled: Boolean = true,
	) : UpkeepSteps {
		val calls = mutableListOf<String>()

		override fun settled() = settled

		override fun moveEndpoint() = moved.also { calls += "move" }

		override fun check(force: Boolean) = checked.also { calls += if (force) "forced check" else "check" }

		override fun registerIfDue() {
			calls += "register if due"
		}
	}

	private fun steps(moved: Upkeep = Upkeep.Done, checked: Upkeep = Upkeep.Done, settled: Boolean = true) =
		ReenrollProcess(serving()).run { Steps(ledger, killSwitch, moved, checked, settled) }

	@Test
	fun `a move comes before the check and either asking for a retry comes back later`() {
		for ((moved, checked, expected) in listOf(
			Triple(Upkeep.Done, Upkeep.Done, Upkeep.Done),
			Triple(Upkeep.Done, Upkeep.Retry, Upkeep.Retry),
			Triple(Upkeep.Retry, Upkeep.Done, Upkeep.Retry),
			Triple(Upkeep.Retry, Upkeep.Retry, Upkeep.Retry),
			Triple(Upkeep.Done, Upkeep.Gone, Upkeep.Gone),
			Triple(Upkeep.Retry, Upkeep.Gone, Upkeep.Gone),
		)) {
			val steps = steps(moved, checked)
			assertEquals("$moved, $checked", expected, UpkeepRound(steps).run(forceCheck = true))
			assertEquals("$moved, $checked", listOf("move", "forced check", "register if due"), steps.calls)
		}
	}

	@Test
	fun `a move that failed verification or lost its record needs no check`() {
		for ((moved, calls) in listOf(
			Upkeep.Unverified to listOf("move"),
			Upkeep.Outdated to listOf("move"),
			Upkeep.Gone to listOf("move", "register if due"),
		)) {
			val steps = steps(moved)
			assertEquals(moved, UpkeepRound(steps).run(forceCheck = true))
			assertEquals("$moved", calls, steps.calls)
		}
	}

	@Test
	fun `a check that failed verification registers nothing`() {
		for (checked in listOf(Upkeep.Unverified, Upkeep.Outdated)) {
			val steps = steps(checked = checked)
			assertEquals(checked, UpkeepRound(steps).run(forceCheck = true))
			assertEquals(listOf("move", "forced check"), steps.calls)
			assertEquals(checked.stop, steps.ledger.takeStop())
		}
	}

	@Test
	fun `opening the app asks for a check that may wait and does nothing while it is put off`() {
		val steps = steps()
		assertEquals(Upkeep.Done, UpkeepRound(steps).opened())
		assertEquals(listOf("move", "check", "register if due"), steps.calls)
		val putOff = steps().apply { ledger.putOffCheck(60) }
		assertEquals(Upkeep.Done, UpkeepRound(putOff).opened())
		assertEquals(emptyList<String>(), putOff.calls)
	}

	@Test
	fun `nothing is asked while a stop is unfinished`() {
		for (run in listOf<UpkeepRound.() -> Upkeep>({ opened() }, { run(forceCheck = false) }, { run(forceCheck = true) })) {
			val steps = steps(settled = false)
			steps.ledger.putOffCheck(60)
			assertEquals(Upkeep.Retry, UpkeepRound(steps).run())
			assertEquals(emptyList<String>(), steps.calls)
		}
	}

	@Test
	fun `a token the check adopts is registered`() {
		for (round in rounds) {
			val device = serving().apply { server.records[record] = "id:rotated" }
			assertEquals(Upkeep.Done, ReenrollProcess(device).round())
			assertEquals(setOf("id:rotated"), device.grindr.live.keys)
		}
	}

	@Test
	fun `an endpoint that moved is checked in the same round`() {
		for (round in rounds) {
			val device = serving()
			val process = ReenrollProcess(device)
			process.ledger.endpointChanged("relay-a", next)
			assertEquals(Upkeep.Done, process.round())
			assertEquals(next, process.ledger.enrollment())
			assertEquals(listOf("update", "confirm") + setOf(firstCall, "lookup"), device.server.calls)
		}
	}

	@Test
	fun `a server that asks for time is not asked again in the same round`() {
		val device = serving()
		val process = ReenrollProcess(device)
		process.ledger.endpointChanged("relay-a", next)
		device.server.answer = { if (it == "update") retry(afterMs = 300_000) else ready(OLD) }
		assertEquals(Upkeep.Retry, process.hourlyCheck())
		assertEquals(setOf("update"), device.server.calls.toSet())
	}

	@Test
	fun `a round against a server without STABLE deletes the token at Grindr, keeps Fast Mode and fires nothing`() {
		assumeTrue(attested)
		val device = serving()
		val process = ReenrollProcess(device)
		device.server.answer = { if (it == "lookup") failed(ServerOutcome.Paused) else null }
		assertEquals(Upkeep.Done, process.hourlyCheck())
		assertTrue(process.ledger.paused())
		assertEquals("relay-a", process.ledger.instance())
		assertEquals(emptySet<String>(), device.grindr.live.keys)
		assertFalse(process.killSwitch.unfinished())
		assertNull(process.ledger.takeStop())

		device.server.answer = { null }
		assertEquals(Upkeep.Done, process.hourlyCheck())
		assertFalse(process.ledger.paused())
		assertEquals(setOf(OLD), device.grindr.live.keys)
	}

	companion object {
		@JvmStatic
		@Parameterized.Parameters(name = "attested {0}")
		fun servers() = listOf(false, true)
	}
}
