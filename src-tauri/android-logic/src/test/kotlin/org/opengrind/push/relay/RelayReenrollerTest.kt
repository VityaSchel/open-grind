package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized
import org.opengrind.push.RelayBreak
import org.opengrind.push.RelayStop
import org.opengrind.push.relay.FakeServer.Companion.failed
import org.opengrind.push.relay.FakeServer.Companion.ready
import org.opengrind.push.relay.FakeServer.Companion.registering
import org.opengrind.push.relay.FakeServer.Companion.retry
import org.opengrind.push.relay.PairingBench.Companion.PROFILE
import org.opengrind.push.relay.ReenrollDevice.Companion.OLD

@RunWith(Parameterized::class)
class RelayReenrollerTest(private val attested: Boolean) {
	private val device = ReenrollDevice(attested)
	private val server = device.server
	private val process = ReenrollProcess(device)
	private val ledger = process.ledger
	private val record = RelayFixtures.enrollment().record
	private val checkCalls = if (attested) listOf("lookup") else listOf("check", "lookup")
	private val keyCalls = if (attested) listOf("lookup") else listOf("lookup", "check")

	private fun attempt() = process.reenroller.attempt()

	private fun answering(vararg replies: Pair<String, ServerReply>) {
		val byCall = replies.toMap()
		server.answer = { byCall[it] }
	}

	@Test
	fun `a record the server lost is enrolled again and its token replaces the old one`() {
		process.reenrolls()
		assertEquals(checkCalls + keyCalls + listOf("enroll", "confirm"), server.calls)
		assertEquals("id:new1", ledger.fcmToken())
		assertEquals(server.records[record], ledger.fcmToken())
		assertEquals(mapOf("id:new1" to PROFILE), device.grindr.live)
		assertEquals(listOf("register id:new1", "unregister $OLD"), device.grindr.calls)
		assertEquals(setOf("id:new1"), ledger.everyToken())
		assertNull(ledger.reenrollRun())
		assertNull(device.scheduledMs)
		assertNull(ledger.broken())
		assertNull(ledger.takeStop())
	}

	@Test
	fun `the new token is registered before the old one is deleted`() {
		assertEquals(Reenrollment.Enrolled, attempt())
		assertEquals(emptyList<String>(), device.grindr.calls)
		assertEquals(setOf(OLD), ledger.pendingDelete())
		process.registrar.register()
		assertEquals(listOf("register id:new1", "unregister $OLD"), device.grindr.calls)
	}

	@Test
	fun `a registration Grindr refuses to take deletes nothing`() {
		attempt()
		device.grindr.signedInAs = null
		process.registrar.register()
		assertEquals(listOf("register id:new1"), device.grindr.calls)
		assertEquals(setOf(OLD, "id:new1"), ledger.everyToken())
	}

	@Test
	fun `a lookup that answers anything but gone enrolls nothing`() {
		server.records[record] = OLD
		for ((reply, later) in listOf(
			ready(OLD) to null,
			registering() to null,
			retry() to null,
			retry(afterMs = 30_000) to 30_000L,
			failed(ServerOutcome.Refused) to null,
			failed(ServerOutcome.Exists) to null,
			failed(ServerOutcome.DestinationRejected) to null,
			failed(ServerOutcome.DestinationFull) to null,
		)) {
			answering("lookup" to reply)
			server.calls.clear()
			assertEquals(Reenrollment.Later(later), attempt())
			assertEquals(listOf("lookup"), server.calls)
			assertEquals(OLD, ledger.fcmToken())
			assertNull(ledger.broken())
		}
	}

	@Test
	fun `a token named by a record that is not ready is not adopted`() {
		for (state in listOf(RecordState.Registering, null)) {
			answering("lookup" to ServerReply(ServerOutcome.Done, state = state, fcmToken = "id:early"))
			server.calls.clear()
			assertEquals("$state", Reenrollment.Later(null), attempt())
			assertEquals("$state", listOf("lookup"), server.calls)
			assertEquals("$state", OLD, ledger.fcmToken())
			assertEquals("$state", emptySet<String>(), ledger.pendingDelete())
		}
	}

	@Test
	fun `an enrollment a killed process confirmed is found by its new token`() {
		server.records[record] = "id:found"
		assertEquals(Reenrollment.Later(null, adopted = true), attempt())
		assertEquals(listOf("lookup"), server.calls)
		assertEquals("id:found", ledger.fcmToken())
		assertEquals(setOf(OLD), ledger.pendingDelete())
	}

	@Test
	fun `every refusal of an enroll or a confirm is tried again later and breaks nothing`() {
		val refusals = listOf(
			failed(ServerOutcome.Refused),
			failed(ServerOutcome.Gone),
			failed(ServerOutcome.CredentialRejected),
			failed(ServerOutcome.DestinationRejected),
			failed(ServerOutcome.DestinationFull),
			failed(ServerOutcome.Exists),
		)
		for (call in listOf("enroll", "confirm")) {
			for (refusal in refusals) {
				answering(call to refusal)
				assertEquals("$call ${refusal.outcome}", Reenrollment.Later(null), attempt())
				assertNull(ledger.broken())
				assertEquals(OLD, ledger.fcmToken())
				assertNull(ledger.takeStop())
				assertEquals(emptySet<RelayRecord>(), ledger.orphanedRecords())
			}
		}
	}

	@Test
	fun `enrollment closed for an upgrade is tried once and then later, no sooner than asked`() {
		answering("enroll" to retry(afterMs = 30_000))
		assertEquals(Reenrollment.Later(30_000), attempt())
		assertEquals(keyCalls + "enroll", server.calls)
		assertEquals(emptyList<Long>(), process.waits.pauses)
	}

	@Test
	fun `a proof that never arrives is tried again later`() {
		process.waits.proof = null
		assertEquals(Reenrollment.Later(null), attempt())
		assertEquals(keyCalls + List(5) { "enroll" }, server.calls)
	}

	@Test
	fun `a confirm still registering polls and then waits for the next try`() {
		answering("confirm" to registering())
		server.onCall = { if (it == "enroll") answering("confirm" to registering(), "lookup" to registering()) }
		assertEquals(Reenrollment.Later(null), attempt())
		assertEquals(RelayEnroller.LOOKUP_DELAYS_MS, process.waits.pauses)
		assertEquals(OLD, ledger.fcmToken())
	}

	@Test
	fun `a token that comes up while polling is committed`() {
		var lookups = 0
		server.answer = { call ->
			when (call) {
				"confirm" -> registering()
				"lookup" -> {
					lookups += 1
					when (lookups) {
						1 -> failed(ServerOutcome.Gone)
						2 -> registering()
						else -> ready("id:late")
					}
				}
				else -> null
			}
		}
		assertEquals(Reenrollment.Enrolled, attempt())
		assertEquals("id:late", ledger.fcmToken())
	}

	@Test
	fun `a verification failure at any call fires the kill switch and an unapproved image the update prompt`() {
		for ((outcome, upkeep) in listOf(
			ServerOutcome.Unverified to Upkeep.Unverified,
			ServerOutcome.Outdated to Upkeep.Outdated,
		)) {
			for (call in keyCalls + listOf("enroll", "confirm")) {
				answering(call to failed(outcome))
				assertEquals("$call $outcome", Reenrollment.Stopped(upkeep), attempt())
				assertEquals(OLD, ledger.fcmToken())
			}
		}
		answering("enroll" to failed(ServerOutcome.Unverified))
		process.flow.recordGone(spread = false)
		assertNull(ledger.instance())
		assertEquals(RelayStop.Unverified, ledger.takeStop())
	}

	@Test
	fun `a changed relay key keeps its own path and enrolls nothing`() {
		answering("check" to failed(ServerOutcome.KeysChanged))
		if (attested) {
			server.records[record] = OLD
			server.serverKeys = RelayFixtures.boots[1].keys()
		}
		assertEquals(Reenrollment.Over, attempt())
		assertEquals(RelayBreak.RelayKeyChanged, ledger.broken())
		assertEquals(keyCalls, server.calls)
	}

	@Test
	fun `a rejected credential or registration keeps its own path`() {
		for ((reply, reason) in listOf(
			failed(ServerOutcome.CredentialRejected) to RelayBreak.CredentialRejected,
			ServerReply(ServerOutcome.Done, state = RecordState.Rejected) to RelayBreak.RecordGone,
		)) {
			answering("lookup" to reply)
			assertEquals(Reenrollment.Over, attempt())
			assertEquals(reason, ledger.broken())
			ledger.clearBreak("relay-a", reason)
		}
	}

	@Test
	fun `a late resync of the old enrollment does not bring its token back`() {
		val proof = RelayProof(ts = device.now + 500, code = RelayFixtures.PROOF_CODE)
		process.waits.proof = proof
		process.reenrolls()
		for (ts in listOf(proof.ts - 400, proof.ts)) {
			assertFalse(ledger.acceptResync("relay-a", ts = ts, fcmToken = OLD))
			assertEquals("id:new1", ledger.fcmToken())
		}
		assertTrue(ledger.acceptResync("relay-a", ts = proof.ts + 1, fcmToken = "id:new2"))
	}

	@Test
	fun `nothing is asked while a setup is in progress, and the run goes on`() {
		device.setupInProgress = true
		ledger.beginReenroll()
		process.flow.tryNow()
		assertEquals(emptyList<String>(), server.calls)
		assertNotNull(ledger.reenrollRun())
		assertNotNull(device.scheduledMs)
	}

	@Test
	fun `an endpoint move goes first and the run goes on`() {
		ledger.endpointChanged("relay-a", RelayFixtures.enrollment(to = "https://up.example.net/next"))
		ledger.beginReenroll()
		process.flow.tryNow()
		assertEquals(emptyList<String>(), server.calls)
		assertNotNull(ledger.reenrollRun())
	}

	@Test
	fun `a pairing broken any other way, torn down or stopping is not enrolled again`() {
		for (undo in listOf<() -> Unit>(
			{ ledger.markBroken(RelayBreak.Unregistered, "relay-a") },
			{ ledger.retire() },
			{ ledger.beginStop(RelayStop.Unverified) },
		)) {
			undo()
			assertEquals(Reenrollment.Over, attempt())
			assertEquals(emptyList<String>(), server.calls)
			ledger.clearBreak("relay-a", RelayBreak.Unregistered)
			ledger.unretire()
			ledger.endStop()
		}
	}

	@Test
	fun `a run whose window is over tries nothing and leaves the rest to the hourly check`() {
		server.records[record] = OLD
		process.flow.woken()
		while (device.scheduledMs != null) process.jobRuns()
		assertNull(ledger.reenrollRun())
		server.restart()
		process.reenrolls()
		assertEquals("id:new1", ledger.fcmToken())
	}

	@Test
	fun `a planned upgrade is ridden out from the wake to the new server`() {
		server.records[record] = OLD
		process.flow.woken()
		assertEquals(180_000L, device.scheduledMs)
		repeat(3) { process.jobRuns() }
		assertEquals(listOf("lookup", "lookup", "lookup"), server.calls)
		server.restart()
		answering("enroll" to retry(afterMs = 30_000))
		process.jobRuns()
		assertEquals(OLD, ledger.fcmToken())
		server.answer = { null }
		process.jobRuns()
		assertEquals("id:new1", ledger.fcmToken())
		assertEquals(mapOf("id:new1" to PROFILE), device.grindr.live)
		assertNull(device.scheduledMs)
	}

	@Test
	fun `a token the old server rotated before it exits is registered and the wake's run goes on`() {
		server.records[record] = "id:rotated"
		process.flow.woken()
		process.jobRuns()
		assertEquals(mapOf("id:rotated" to PROFILE), device.grindr.live)
		assertNotNull(ledger.reenrollRun())
		assertNotNull(device.scheduledMs)
		server.restart()
		process.jobRuns()
		assertEquals("id:new1", ledger.fcmToken())
		assertEquals(mapOf("id:new1" to PROFILE), device.grindr.live)
	}

	@Test
	fun `opening the app after a crash restart enrolls again at once`() {
		process.appOpens()
		assertEquals("id:new1", ledger.fcmToken())
		assertEquals(mapOf("id:new1" to PROFILE), device.grindr.live)
	}

	@Test
	fun `opening the app over and over while enrollment is closed asks to enroll once per fifteen minutes`() {
		answering("enroll" to retry(afterMs = 30_000))
		repeat(60 * 60) {
			process.appOpens()
			device.now += 1
		}
		assertEquals(4, server.calls.count { it == "enroll" })
	}

	@Test
	fun `opening the app and the hourly check at once enroll once`() {
		device.now += 3_600
		process.appOpens()
		process.hourlyCheck()
		assertEquals(1, server.calls.count { it == "enroll" })
		assertEquals(mapOf("id:new1" to PROFILE), device.grindr.live)
	}

	@Test
	fun `the hourly check keeps the run a wake began and the backoff it has reached`() {
		process.flow.woken()
		answering("enroll" to retry())
		process.jobRuns()
		val run = ledger.reenrollRun()!!
		assertEquals(1L, run.tries)
		process.hourlyCheck()
		assertEquals(run.copy(tries = 2L), ledger.reenrollRun())
	}

	@Test
	fun `two triggers at once enroll once`() {
		process.flow.woken()
		process.hourlyCheck()
		assertNull(device.scheduledMs)
		process.flow.tryNow()
		process.hourlyCheck()
		assertEquals(1, server.calls.count { it == "enroll" })
		assertEquals(mapOf("id:new1" to PROFILE), device.grindr.live)
	}

	@Test
	fun `a wake during an enrollment keeps its own run`() {
		server.onCall = { if (it == "confirm") process.flow.woken() }
		process.reenrolls()
		assertEquals("id:new1", ledger.fcmToken())
		assertNotNull(ledger.reenrollRun())
		assertNotNull(device.scheduledMs)
	}

	@Test
	fun `a wake during a failing try is not replaced by that try`() {
		ledger.beginReenroll()
		server.records[record] = OLD
		server.onCall = { if (it == "lookup") process.flow.woken() }
		process.flow.tryNow()
		assertEquals(180_000L, device.scheduledMs)
		assertEquals(0L, ledger.reenrollRun()?.tries)
		assertTrue(process.plan.active() != null)
	}

	companion object {
		@JvmStatic
		@Parameterized.Parameters(name = "attested {0}")
		fun servers() = listOf(false, true)
	}
}
