package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized
import org.opengrind.push.RelayBreak
import org.opengrind.push.RelayStop
import org.opengrind.push.relay.PairingBench.Companion.OTHER_PROFILE
import org.opengrind.push.relay.PairingBench.Companion.PROFILE

@RunWith(Parameterized::class)
class ReenrollRaceTest(private val attested: Boolean) {
	private val old = RelayFixtures.enrollment()
	private val theirs = RelayEnrollment.of("https://up.example.net/theirs", RelayFixtures.SMALL_P256DH, RelayFixtures.AUTH)!!

	private fun restarted() = ReenrollDevice(attested).apply {
		server.restart(RelayFixtures.boots[if (attested) 1 else 0].keys())
	}

	private fun alarm(device: ReenrollDevice, process: ReenrollProcess): SignedEnvelope {
		val signer = RelayFixtures.boots.first { it.relayKey == process.ledger.relayKey() }
		return signer.signs("""{"type":"alarm","ts":${device.now},"reason":"policy:key"}""")
	}

	private fun steps(): Int = ReenrollProcess(restarted()).apply { reenrolls() }.steps

	private fun interrupted(
		at: Int,
		event: (ReenrollDevice, ReenrollProcess) -> Unit,
	): Pair<ReenrollDevice, ReenrollProcess> {
		val device = restarted()
		val process = ReenrollProcess(device)
		var fired = false
		process.onStep = { step, sending ->
			if (step == at && !fired) {
				fired = true
				device.server.inFlight = if (sending) 1 else 0
				device.server.cutOff = true
				event(device, process)
			}
		}
		process.reenrolls()
		if (!fired) event(device, process)
		device.drain()
		assertEquals(emptyList<String>(), device.grindr.deletedInUse)
		return device to process
	}

	private fun eachStep(
		event: (ReenrollDevice, ReenrollProcess) -> Unit,
		check: (label: String, device: ReenrollDevice, process: ReenrollProcess) -> Unit,
	) {
		for (at in 1..steps() + 1) {
			val (device, process) = interrupted(at, event)
			check("at step $at", device, process)
		}
	}

	private fun tearDown(device: ReenrollDevice, process: ReenrollProcess) {
		process.ledger.retire()
		device.tearingDown = true
		process.waits.cancelled = true
		device.worker += { process.registrar.unregisterAll() }
		device.drain()
	}

	private fun signOut(device: ReenrollDevice, process: ReenrollProcess) {
		tearDown(device, process)
		device.grindr.signedInAs = null
		process.ledger.forget()
		process.ledger.dropOrphans()
	}

	@Test
	fun `signing out wins, leaving no token and no pairing`() {
		eachStep(::signOut) { label, device, process ->
			assertEquals(label, emptyMap<String, String>(), device.grindr.live)
			assertNull(label, process.ledger.instance())
			assertNull(label, process.ledger.orphans())
			assertNull(label, process.ledger.reenrollRun())
			process.maintenance.unenrollOrphans()
			assertEquals(label, emptyMap<RelayRecord, String>(), device.server.records)
		}
	}

	@Test
	fun `withdrawing consent wins, leaving no token and no pairing`() {
		eachStep({ device, process ->
			tearDown(device, process)
			process.ledger.forget()
		}) { label, device, process ->
			process.registrar.deleteOrphans()
			process.maintenance.unenrollOrphans()
			assertEquals(label, emptyMap<String, String>(), device.grindr.live)
			assertNull(label, process.ledger.instance())
			assertEquals(label, emptyMap<RelayRecord, String>(), device.server.records)
		}
	}

	@Test
	fun `a record the server made after the unenroll ran is unenrolled again`() {
		eachStep({ device, process ->
			tearDown(device, process)
			process.ledger.forget()
			process.maintenance.unenrollOrphans()
		}) { label, device, process ->
			process.maintenance.unenrollOrphans()
			assertEquals(label, emptyMap<RelayRecord, String>(), device.server.records)
			assertEquals(label, emptySet<RelayRecord>(), process.ledger.orphanedRecords())
		}
	}

	@Test
	fun `another account's new pairing is left exactly as it was made`() {
		eachStep({ device, process ->
			signOut(device, process)
			device.grindr.signedInAs = OTHER_PROFILE
			device.server.records[theirs.record] = "id:theirs"
			process.ledger.commit(device.commitment("id:theirs", theirs, profileId = OTHER_PROFILE))
			process.registrar.register()
		}) { label, device, process ->
			assertEquals(label, mapOf("id:theirs" to OTHER_PROFILE), device.grindr.live)
			assertEquals(label, "id:theirs", process.ledger.fcmToken())
			assertEquals(label, setOf("id:theirs"), process.ledger.everyToken())
			assertEquals(label, theirs, process.ledger.enrollment())
			assertNull(label, process.ledger.broken())
			process.maintenance.unenrollOrphans()
			assertEquals(label, mapOf(theirs.record to "id:theirs"), device.server.records)
		}
	}

	@Test
	fun `an alarm wins and the server that raised it hears nothing more`() {
		eachStep({ device, process ->
			device.tearingDown = true
			process.killSwitch.fireOn(alarm(device, process))
		}) { label, device, process ->
			process.registrar.deleteOrphans()
			assertEquals(label, emptyMap<String, String>(), device.grindr.live)
			assertNull(label, process.ledger.instance())
			assertNull(label, process.ledger.reenrollRun())
			assertEquals(label, RelayStop.Alarm, process.ledger.takeStop())
			process.maintenance.unenrollOrphans()
			assertEquals(label, device.server.inFlight, device.server.sentAfterCutoff.size)
			assertEquals(label, emptySet<RelayRecord>(), process.ledger.orphanedRecords())
		}
	}

	@Test
	fun `an alarm that is only recorded so far already stops the attempt`() {
		val steps = ReenrollProcess(restarted()).apply {
			beforeItsJob()
			tries()
		}.steps
		var raised = 0
		for (at in 1..steps) {
			val device = restarted()
			val process = ReenrollProcess(device)
			process.beforeItsJob()
			var tokenAtAlarm: String? = null
			process.onStep = { step, sending ->
				if (step == at && tokenAtAlarm == null) {
					device.server.inFlight = if (sending) 1 else 0
					device.server.cutOff = true
					tokenAtAlarm = process.ledger.fcmToken()
					process.alarms.record(RelayAlarm(ts = device.now, reason = "policy:key"), received = device.now)
				}
			}
			process.tries()
			if (tokenAtAlarm == null) continue
			raised += 1
			val label = "at step $at"
			assertEquals(label, device.server.inFlight, device.server.sentAfterCutoff.size)
			assertEquals(label, tokenAtAlarm, process.ledger.fcmToken())
			device.tearingDown = true
			process.killSwitch.settled()
			device.drain()
			process.registrar.deleteOrphans()
			assertNull(label, process.ledger.instance())
			assertEquals(label, emptyMap<String, String>(), device.grindr.live)
		}
		assertTrue("the alarm was raised at only $raised steps", raised >= 5)
	}

	@Test
	fun `a failed check that is only recorded so far already stops the attempt`() {
		for (stop in listOf(RelayStop.Unverified, RelayStop.Outdated)) {
			val steps = ReenrollProcess(restarted()).apply {
				beforeItsJob()
				tries()
			}.steps
			var recorded = 0
			for (at in 1..steps) {
				val device = restarted()
				val process = ReenrollProcess(device)
				process.beforeItsJob()
				var tokenThen: String? = null
				process.onStep = { step, sending ->
					if (step == at && tokenThen == null) {
						device.server.inFlight = if (sending) 1 else 0
						device.server.cutOff = true
						tokenThen = process.ledger.fcmToken()
						process.ledger.beginStop(stop)
					}
				}
				process.tries()
				if (tokenThen == null) continue
				recorded += 1
				val label = "$stop at step $at"
				assertEquals(label, device.server.inFlight, device.server.sentAfterCutoff.size)
				assertEquals(label, tokenThen, process.ledger.fcmToken())
				device.tearingDown = true
				process.killSwitch.settled()
				device.drain()
				process.registrar.deleteOrphans()
				assertNull(label, process.ledger.instance())
				assertEquals(label, emptyMap<String, String>(), device.grindr.live)
				assertEquals(label, stop, process.ledger.takeStop())
				assertEquals(label, emptySet<RelayRecord>(), process.ledger.orphanedRecords())
			}
			assertTrue("the stop was recorded at only $recorded steps", recorded >= 5)
		}
	}

	@Test
	fun `a try that fails verification stops Fast Mode and tells it once`() {
		for ((outcome, upkeep) in listOf(
			ServerOutcome.Unverified to Upkeep.Unverified,
			ServerOutcome.Outdated to Upkeep.Outdated,
		)) {
			for (call in setOf("lookup", if (attested) "lookup" else "check", "enroll", "confirm")) {
				val device = restarted().apply { tearingDown = true }
				val process = ReenrollProcess(device)
				process.beforeItsJob()
				device.server.answer = { if (it == call) FakeServer.failed(outcome) else null }
				process.tries()
				device.drain()
				assertEquals("$call $outcome", call, device.server.calls.last())
				assertNull("$call $outcome", process.ledger.instance())
				assertEquals("$call $outcome", emptyMap<String, String>(), device.grindr.live)
				assertEquals("$call $outcome", upkeep.stop, process.ledger.takeStop())
				assertNull("$call $outcome", process.ledger.takeStop())
			}
		}
	}

	@Test
	fun `a kill switch wins and the server that failed it hears nothing more`() {
		for (upkeep in listOf(Upkeep.Unverified, Upkeep.Outdated)) {
			eachStep({ device, process ->
				device.tearingDown = true
				process.killSwitch.fireOn(upkeep)
			}) { label, device, process ->
				process.registrar.deleteOrphans()
				assertEquals(label, emptyMap<String, String>(), device.grindr.live)
				assertNull(label, process.ledger.instance())
				assertNull(label, process.ledger.reenrollRun())
				assertEquals(label, upkeep.stop, process.ledger.takeStop())
				process.maintenance.unenrollOrphans()
				assertEquals(label, device.server.inFlight, device.server.sentAfterCutoff.size)
				assertEquals(label, emptySet<RelayRecord>(), process.ledger.orphanedRecords())
			}
		}
	}

	@Test
	fun `an endpoint move wins and the pairing ends up at the new endpoint`() {
		val next = RelayEnrollment.of("https://up.example.net/next", RelayFixtures.SMALL_P256DH, RelayFixtures.AUTH)!!
		eachStep({ _, process ->
			process.ledger.endpointChanged("relay-a", next)
			process.waits.cancelled = true
		}) { label, device, process ->
			assertEquals(label, RelayBreak.EndpointChanged, process.ledger.broken())
			assertEquals(label, old, process.ledger.enrollment())
			val mover = ReenrollProcess(device)
			if (mover.maintenance.moveEndpoint(FakeWaits()) == Upkeep.Gone) mover.flow.recordGone(spread = true)
			repeat(2) { ReenrollProcess(device).reenrolls() }
			val ledger = ReenrollProcess(device).ledger
			assertEquals(label, next, ledger.enrollment())
			assertNull(label, ledger.broken())
			assertEquals(label, device.server.records[next.record], ledger.fcmToken())
			assertEquals(label, mapOf(ledger.fcmToken() to PROFILE), device.grindr.live)
			assertEquals(label, emptySet<String>(), ledger.pendingDelete())
		}
	}

	@Test
	fun `a setup that begins wins and one that is given up leaves the pairing to the next try`() {
		eachStep({ device, process ->
			device.setupInProgress = true
			process.waits.cancelled = true
		}) { label, device, process ->
			assertTrue(label, process.ledger.paired())
			device.setupInProgress = false
			repeat(2) { ReenrollProcess(device).reenrolls() }
			val ledger = ReenrollProcess(device).ledger
			assertEquals(label, device.server.records[old.record], ledger.fcmToken())
			assertEquals(label, mapOf(ledger.fcmToken() to PROFILE), device.grindr.live)
		}
	}

	@Test
	fun `a setup that commits wins and keeps only its own token`() {
		eachStep({ device, process ->
			process.waits.cancelled = true
			device.server.records[theirs.record] = "id:setup"
			process.ledger.commit(device.commitment("id:setup", theirs, instance = "relay-b"))
			device.worker += { process.registrar.register() }
		}) { label, device, process ->
			assertEquals(label, "relay-b", process.ledger.instance())
			assertEquals(label, "id:setup", process.ledger.fcmToken())
			assertEquals(label, mapOf("id:setup" to PROFILE), device.grindr.live)
			assertEquals(label, emptySet<String>(), process.ledger.pendingDelete())
			assertNull(label, process.ledger.reenrollRun())
			assertFalse(label, process.ledger.broken() != null)
		}
	}

	private fun ReenrollProcess.beforeItsJob() {
		if (attested) flow.recordGone(spread = true)
	}

	private fun ReenrollProcess.tries() = if (attested) flow.tryNow() else flow.recordGone(spread = true)

	companion object {
		@JvmStatic
		@Parameterized.Parameters(name = "attested {0}")
		fun servers() = listOf(false, true)
	}
}
