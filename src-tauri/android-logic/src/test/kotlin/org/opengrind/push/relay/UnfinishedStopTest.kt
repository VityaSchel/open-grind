package org.opengrind.push.relay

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
import org.opengrind.push.relay.PairingBench.Companion.NOW
import org.opengrind.push.relay.ReenrollDevice.Companion.OLD

@RunWith(Parameterized::class)
class UnfinishedStopTest(
	private val upkeep: Upkeep,
	private val outcome: ServerOutcome,
	private val attested: Boolean,
) {
	private val next = RelayEnrollment.of("https://up.example.net/next", RelayFixtures.SMALL_P256DH, RelayFixtures.AUTH)!!
	private val effects = listOf(
		BEFORE_FORGETTING,
		"cancel jobs",
		"schedule orphan cleanup",
		"leave relay",
		"attempt",
	)

	private val triggers = mapOf<String, ReenrollProcess.() -> Unit>(
		"check" to { maintenance.check(force = true) },
		"app open" to { appOpens() },
		"hourly job" to { hourlyCheck() },
		"endpoint move" to {
			ledger.endpointChanged("relay-a", next)
			maintenance.moveEndpoint(waits)
		},
		"wake" to {
			wake.takes(RelayFixtures.signedBy("""{"type":"reenroll","ts":$NOW}""", RelayFixtures.REFERENCE_SCALAR))
			jobRuns()
		},
		"re-enroll job" to {
			ledger.beginReenroll()
			flow.tryNow()
		},
		"record gone" to { flow.recordGone(spread = true) },
		"setup keys" to { server.keys() },
		"setup enroll" to { RelayEnroller(server, setupWaits).enroll(next) },
		"unenroll job" to {
			ledger.queueUnenroll(next.record)
			maintenance.unenrollOrphans()
		},
		"register job" to { registrar.register() },
	)

	private fun raised(fails: (String) -> Boolean): Pair<ReenrollDevice, ReenrollProcess> {
		val device = ReenrollDevice(attested)
		device.tearingDown = true
		val process = ReenrollProcess(device, fails = fails)
		assertTrue(process.killSwitch.fireOn(upkeep))
		device.drain()
		return device to process
	}

	private fun assertUnused(device: ReenrollDevice, label: String) {
		assertEquals(label, emptyList<String>(), device.server.calls)
		assertFalse(label, device.grindr.calls.any { it.startsWith("register") })
	}

	private fun assertStopped(device: ReenrollDevice, process: ReenrollProcess, label: String) {
		assertFalse(label, process.killSwitch.unfinished())
		assertNull(label, process.ledger.instance())
		assertEquals(label, upkeep.stop, process.ledger.takeStop())
		process.registrar.deleteOrphans()
		assertEquals(label, emptyMap<String, String>(), device.grindr.live)
	}

	@Test
	fun `a stop whose finish throws once is finished by whatever runs next, which reaches no server`() {
		for (failing in effects) {
			for ((name, trigger) in triggers - "setup enroll") {
				val label = "$failing fails once, then $name"
				var left = 1
				val (device, process) = raised { it == failing && left-- > 0 }
				assertTrue(label, process.killSwitch.unfinished())
				assertEquals(label, 1, process.unfinished.size)
				process.trigger()
				device.drain()
				assertUnused(device, label)
				process.killSwitch.settled()
				device.drain()
				assertStopped(device, process, label)
			}
		}
	}

	@Test
	fun `a setup whose call finishes the stop has that call refused and starts over with a check of the server`() {
		for (failing in effects) {
			var left = 1
			val (device, process) = raised { it == failing && left-- > 0 }
			device.server.answer = { ServerReply(outcome) }
			val enrolled = RelayEnroller(process.server, process.setupWaits).enroll(next)
			assertEquals(failing, outcome, (enrolled as Enrolled.Failed).outcome)
			assertEquals(failing, listOf("enroll"), device.server.calls)
			assertFalse(failing, enrolled.leavesRecord)
		}
	}

	@Test
	fun `a stop whose finish throws once is finished by the trigger itself where that only tries to finish it`() {
		for (name in listOf("check", "app open", "hourly job", "endpoint move", "re-enroll job", "setup keys", "register job")) {
			var left = 1
			val (_, process) = raised { it == BEFORE_FORGETTING && left-- > 0 }
			triggers.getValue(name)(process)
			assertFalse(name, process.killSwitch.unfinished())
			assertNull(name, process.ledger.instance())
		}
	}

	@Test
	fun `a stop whose finish always throws leaves the server unreachable through every path`() {
		for (failing in effects) {
			val (device, process) = raised { it == failing }
			for (round in 1..3) {
				for ((name, trigger) in triggers) {
					val label = "$failing always fails, round $round, $name"
					process.trigger()
					device.drain()
					assertUnused(device, label)
					assertTrue(label, process.killSwitch.unfinished())
				}
			}
			assertNull(failing, process.ledger.target()?.takeIf { process.killSwitch.settled() })
		}
	}

	@Test
	fun `every start and job tries again and says so when it fails`() {
		for (failing in effects) {
			val (device, first) = raised { it == failing }
			assertEquals(failing, listOf(failing), first.unfinished.map { it.message })
			for (start in 1..3) {
				val restarted = ReenrollProcess(device, fails = { it == failing })
				assertFalse("$failing, start $start", restarted.killSwitch.settled())
				assertEquals("$failing, start $start", listOf(failing), restarted.unfinished.map { it.message })
			}
			val recovered = ReenrollProcess(device)
			assertTrue(failing, recovered.killSwitch.settled())
			device.drain()
			assertStopped(device, recovered, failing)
		}
	}

	@Test
	fun `every call is refused while a stop is unfinished and let through otherwise`() {
		val calls = mapOf<String, PushServerCalls.() -> ServerReply>(
			"keys" to { keys() },
			"check" to { check(RelayFixtures.referenceKey) },
			"enroll" to { enroll(next) },
			"confirm" to { confirm(next, RelayFixtures.PROOF_CODE) },
			"lookup" to { lookup(next.record) },
			"update" to { update(RelayFixtures.enrollment(), next) },
			"unenroll" to { unenroll(next.record) },
		)
		for ((name, call) in calls) {
			val open = ReenrollDevice(attested)
			ReenrollProcess(open).server.call()
			assertEquals(listOf(name), open.server.calls)
			val (device, process) = raised { it == BEFORE_FORGETTING }
			assertEquals(name, ServerOutcome.Retry(null), process.server.call().outcome)
			assertEquals(name, emptyList<String>(), device.server.calls)
		}
	}

	@Test
	fun `a call that finishes the stop itself is still refused, and the next one goes through`() {
		var left = 1
		val (device, process) = raised { it == BEFORE_FORGETTING && left-- > 0 }
		assertEquals(ServerOutcome.Retry(null), process.server.keys().outcome)
		assertEquals(emptyList<String>(), device.server.calls)
		assertFalse(process.killSwitch.unfinished())
		process.server.keys()
		assertEquals(listOf("keys"), device.server.calls)
	}

	@Test
	fun `a move under way when the gate finishes the stop sends nothing more`() {
		val device = ReenrollDevice(attested)
		val process = ReenrollProcess(device)
		var sent = 0
		device.server.onCall = {
			sent += 1
			if (sent == 1) process.ledger.beginStop(upkeep.stop!!)
		}
		device.server.answer = { ServerReply(ServerOutcome.Retry(null)).takeIf { sent == 1 } }
		triggers.getValue("endpoint move")(process)
		assertEquals(1, device.server.calls.size)
		assertFalse(process.killSwitch.unfinished())
	}

	@Test
	fun `a check or a move that finishes the stop itself has nothing to come back for`() {
		for (run in listOf<ReenrollProcess.() -> Upkeep>(
			{ maintenance.check(force = true) },
			{
				ledger.endpointChanged("relay-a", next)
				maintenance.moveEndpoint(waits)
			},
		)) {
			var left = 1
			val (_, process) = raised { it == BEFORE_FORGETTING && left-- > 0 }
			assertEquals(Upkeep.Done, process.run())
		}
	}

	@Test
	fun `a check or a move that cannot finish the stop comes back later without waiting around`() {
		val (_, process) = raised { it == BEFORE_FORGETTING }
		process.ledger.endpointChanged("relay-a", next)
		assertEquals(Upkeep.Retry, process.maintenance.moveEndpoint(process.waits))
		assertEquals(emptyList<Long>(), process.waits.pauses)
		assertEquals(Upkeep.Retry, process.maintenance.check(force = true))
		assertFalse(process.ledger.checkPutOff())
	}

	@Test
	fun `a finish that fails before the pairing is forgotten leaves it paired but unusable`() {
		val (device, process) = raised { it == BEFORE_FORGETTING }
		assertEquals("relay-a", process.ledger.instance())
		assertEquals(Upkeep.Retry, process.maintenance.check(force = true))
		process.ledger.endpointChanged("relay-a", next)
		assertEquals(Upkeep.Retry, process.maintenance.moveEndpoint(FakeWaits()))
		assertEquals(RelayBreak.EndpointChanged, process.ledger.broken())
		assertEquals(Reenrollment.Later(null), process.reenroller.attempt())
		assertEquals(RelayOutcome.Failed, process.registrar.register())
		assertEquals(setOf(OLD), device.grindr.live.keys)
		assertUnused(device, "paired but unusable")
	}

	@Test
	fun `turning Fast Mode off during an unfinished stop never unenrolls at the server that failed`() {
		for (failing in effects) {
			val (device, process) = raised { it == failing }
			assertTrue(failing, process.killSwitch.unfinished())
			process.ledger.forget()
			val recovered = ReenrollProcess(device)
			assertTrue(failing, recovered.killSwitch.settled())
			device.drain()
			recovered.maintenance.unenrollOrphans()
			assertEquals(failing, emptyList<String>(), device.server.calls)
			assertEquals(failing, emptySet<RelayRecord>(), recovered.ledger.orphanedRecords())
			assertEquals(failing, upkeep.stop, recovered.ledger.takeStop())
		}
	}

	@Test
	fun `tokens can still be deleted at Grindr while a stop is unfinished`() {
		val (device, process) = raised { it == "schedule orphan cleanup" }
		assertEquals(RelayOutcome.Done, process.registrar.deleteOrphans())
		assertEquals(emptyMap<String, String>(), device.grindr.live)
		assertTrue(process.killSwitch.unfinished())
	}

	companion object {
		private const val BEFORE_FORGETTING = "unregister distributor"

		@JvmStatic
		@Parameterized.Parameters(name = "{0}, attested {2}")
		fun failedChecks() = listOf(false, true).flatMap { attested ->
			listOf(
				arrayOf(Upkeep.Unverified, ServerOutcome.Unverified, attested),
				arrayOf(Upkeep.Outdated, ServerOutcome.Outdated, attested),
			)
		}
	}
}
