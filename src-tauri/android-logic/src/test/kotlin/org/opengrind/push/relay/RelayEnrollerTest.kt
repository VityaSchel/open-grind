package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized
import org.opengrind.push.relay.FakeServer.Companion.TOKEN
import org.opengrind.push.relay.FakeServer.Companion.failed
import org.opengrind.push.relay.FakeServer.Companion.ready
import org.opengrind.push.relay.FakeServer.Companion.registering
import org.opengrind.push.relay.FakeServer.Companion.retry
import org.opengrind.push.relay.FakeServer.Companion.sequence
import org.opengrind.push.relay.RelayFixtures.PROOF_CODE

@RunWith(Parameterized::class)
class RelayEnrollerTest(attested: Boolean) {
	private val refusal: ((ServerKeys) -> ServerOutcome?)? = if (attested) { _ -> null } else null
	private val server = FakeServer(attested)
	private val waits = FakeWaits()
	private val enroller = RelayEnroller(server, waits)
	private val enrollment = RelayFixtures.enrollment(to = "https://up.example.net/a")
	private val moved = RelayFixtures.enrollment(to = "https://up.example.net/b")

	@Test
	fun `an enrollment confirms the pushed code and hands back the token`() {
		val enrolled = enroller.enroll(enrollment) as Enrolled.Ready
		assertEquals(TOKEN, enrolled.fcmToken)
		assertEquals(1_793_000_000L, enrolled.proofTs)
		assertEquals(
			listOf("enroll https://up.example.net/a", "confirm https://up.example.net/a $PROOF_CODE"),
			server.calls,
		)
		assertFalse(enrolled.leavesRecord)
	}

	@Test
	fun `a distributor that is not connected yet is retried after the wait the server asks for`() {
		server.enroll = sequence(retry(afterMs = 10_000), retry(afterMs = 10_000), ServerReply(ServerOutcome.Done))
		assertTrue(enroller.enroll(enrollment) is Enrolled.Ready)
		assertEquals(listOf(10_000L, 10_000L), waits.pauses)
	}

	@Test
	fun `enrolling gives up once the two minute window would be overrun`() {
		server.enroll = { retry(afterMs = 10_000) }
		val enrolled = enroller.enroll(enrollment) as Enrolled.Failed
		assertEquals(ServerOutcome.Retry(afterMs = 10_000), enrolled.outcome)
		assertEquals(12, waits.pauses.size)
		assertTrue(waits.now <= RelayEnroller.SEND_WINDOW_MS)
		assertFalse(enrolled.confirmed)
	}

	@Test
	fun `a retry without a server wait backs off from two seconds`() {
		server.enroll = sequence(retry(), retry(), retry(), retry(), retry(), ServerReply(ServerOutcome.Done))
		assertTrue(enroller.enroll(enrollment) is Enrolled.Ready)
		assertEquals(listOf(2_000L, 4_000L, 8_000L, 16_000L, 16_000L), waits.pauses)
	}

	@Test(timeout = 10_000)
	fun `a server wait no window can hold ends the enrollment at once`() {
		for (bootedFor in listOf(0L, 5_000_000L)) {
			for (afterMs in listOf(
				Long.MAX_VALUE,
				Long.MAX_VALUE - 1,
				Long.MAX_VALUE - bootedFor,
				Long.MAX_VALUE - RelayEnroller.SEND_WINDOW_MS,
				ServerReply.MAX_SERVER_WAIT_MS,
				RelayEnroller.SEND_WINDOW_MS + 1,
			)) {
				waits.now = bootedFor
				server.calls.clear()
				server.enroll = { retry(afterMs = afterMs) }
				val enrolled = enroller.enroll(enrollment) as Enrolled.Failed
				assertEquals(ServerOutcome.Retry(afterMs = afterMs), enrolled.outcome)
				assertEquals(emptyList<Long>(), waits.pauses)
				assertEquals(1, server.calls.size)
			}
		}
	}

	@Test
	fun `a server wait of zero or less falls back to the backoff`() {
		for (afterMs in listOf(0L, -1L, Long.MIN_VALUE)) {
			waits.pauses.clear()
			server.enroll = sequence(retry(afterMs), retry(afterMs), ServerReply(ServerOutcome.Done))
			assertTrue(enroller.enroll(enrollment) is Enrolled.Ready)
			assertEquals(listOf(2_000L, 4_000L), waits.pauses)
		}
	}

	@Test
	fun `a server wait is never shorter than a second`() {
		server.enroll = sequence(retry(afterMs = 1), ServerReply(ServerOutcome.Done))
		assertTrue(enroller.enroll(enrollment) is Enrolled.Ready)
		assertEquals(listOf(RelayEnroller.MIN_SERVER_WAIT_MS), waits.pauses)
	}

	@Test
	fun `every refusal of the enrollment ends it before any code is awaited`() {
		for (outcome in listOf(
			ServerOutcome.DestinationRejected,
			ServerOutcome.DestinationFull,
			ServerOutcome.Exists,
			ServerOutcome.Unverified,
			ServerOutcome.Outdated,
			ServerOutcome.Refused,
		)) {
			server.calls.clear()
			server.enroll = { failed(outcome) }
			val enrolled = enroller.enroll(enrollment) as Enrolled.Failed
			assertEquals(outcome, enrolled.outcome)
			assertFalse(enrolled.leavesRecord)
			assertEquals(1, server.calls.size)
		}
	}

	@Test
	fun `a code that never arrives ends the enrollment without a confirm`() {
		waits.proof = null
		assertEquals(Enrolled.ProofMissing, enroller.enroll(enrollment))
		assertEquals(listOf("enroll https://up.example.net/a"), server.calls)
	}

	@Test
	fun `a record still registering is looked up at 2, 4, 8, 16 and 32 seconds`() {
		server.confirm = { registering() }
		server.lookup = { registering() }
		val enrolled = enroller.enroll(enrollment) as Enrolled.Ready
		assertNull(enrolled.fcmToken)
		assertEquals(listOf(2_000L, 4_000L, 8_000L, 16_000L, 32_000L), waits.pauses)
		assertEquals(5, server.calls.count { it == "lookup" })
	}

	@Test
	fun `a lookup that finds the token stops polling`() {
		server.confirm = { registering() }
		server.lookup = sequence(registering(), retry(), ready("fid:APA91bLater"))
		val enrolled = enroller.enroll(enrollment) as Enrolled.Ready
		assertEquals("fid:APA91bLater", enrolled.fcmToken)
		assertEquals(listOf(2_000L, 4_000L, 8_000L), waits.pauses)
	}

	@Test
	fun `a record lost while it registers ends the enrollment as gone`() {
		server.confirm = { registering() }
		server.lookup = sequence(registering(), failed(ServerOutcome.Gone))
		val enrolled = enroller.enroll(enrollment) as Enrolled.Failed
		assertEquals(ServerOutcome.Gone, enrolled.outcome)
		assertTrue(enrolled.confirmed)
		assertEquals(listOf(2_000L, 4_000L), waits.pauses)
	}

	@Test
	fun `a confirm whose answer was lost leaves a record to unenroll`() {
		server.confirm = sequence(retry(), failed(ServerOutcome.Gone))
		val enrolled = enroller.enroll(enrollment) as Enrolled.Failed
		assertEquals(ServerOutcome.Gone, enrolled.outcome)
		assertEquals(2, server.calls.count { it.startsWith("confirm") })
		assertTrue(enrolled.leavesRecord)
	}

	@Test
	fun `a confirm the server put off to the end leaves a record to unenroll`() {
		server.confirm = { retry(afterMs = 10_000) }
		val enrolled = enroller.enroll(enrollment) as Enrolled.Failed
		assertEquals(ServerOutcome.Retry(afterMs = 10_000), enrolled.outcome)
		assertTrue(waits.now <= RelayEnroller.CONFIRM_WINDOW_MS)
		assertTrue(enrolled.leavesRecord)
	}

	@Test
	fun `cancelling during the confirm leaves a record to unenroll`() {
		server.confirm = { retry() }
		waits.cancelAfterPauses = 1
		val enrolled = enroller.enroll(enrollment) as Enrolled.Cancelled
		assertTrue(enrolled.leavesRecord)
	}

	@Test
	fun `every refusal of the confirm leaves a record to unenroll`() {
		for (outcome in listOf(
			ServerOutcome.Gone,
			ServerOutcome.CredentialRejected,
			ServerOutcome.DestinationFull,
			ServerOutcome.Exists,
			ServerOutcome.Refused,
		)) {
			server.confirm = { failed(outcome) }
			assertTrue("$outcome", enroller.enroll(enrollment).leavesRecord)
		}
	}

	@Test
	fun `a confirm that fails verification leaves no record to send credentials to`() {
		for (outcome in listOf(ServerOutcome.Unverified, ServerOutcome.Outdated)) {
			server.confirm = { failed(outcome) }
			val enrolled = enroller.enroll(enrollment) as Enrolled.Failed
			assertEquals(outcome, enrolled.outcome)
			assertFalse("$outcome", enrolled.leavesRecord)
		}
	}

	@Test
	fun `nothing is left to unenroll before the confirm was sent`() {
		waits.proof = null
		assertFalse(enroller.enroll(enrollment).leavesRecord)
		for (outcome in listOf(ServerOutcome.Gone, ServerOutcome.Refused, ServerOutcome.Retry(null))) {
			server.enroll = { failed(outcome) }
			assertFalse("$outcome", enroller.enroll(enrollment).leavesRecord)
		}
		assertFalse("confirm" in server.calls.map { it.substringBefore(' ') })
	}

	@Test
	fun `a move whose confirm fails leaves nothing to unenroll`() {
		for (reply in listOf(failed(ServerOutcome.Gone), failed(ServerOutcome.Refused), retry())) {
			server.confirm = { reply }
			assertFalse("${reply.outcome}", enroller.move(enrollment, moved, refusal).leavesRecord)
		}
		waits.cancelAfterPauses = waits.pauses.size
		assertFalse(enroller.move(enrollment, moved, refusal).leavesRecord)
	}

	@Test
	fun `a rejected registration leaves a record to unenroll`() {
		server.confirm = { registering() }
		server.lookup = { ServerReply(ServerOutcome.Done, state = RecordState.Rejected) }
		val enrolled = enroller.enroll(enrollment) as Enrolled.Failed
		assertEquals(ServerOutcome.Refused, enrolled.outcome)
		assertTrue(enrolled.leavesRecord)
	}

	@Test
	fun `a lookup failing verification leaves no record to send credentials to`() {
		for (outcome in listOf(ServerOutcome.Unverified, ServerOutcome.Outdated)) {
			server.confirm = { registering() }
			server.lookup = { failed(outcome) }
			val enrolled = enroller.enroll(enrollment) as Enrolled.Failed
			assertTrue(enrolled.confirmed)
			assertFalse(enrolled.leavesRecord)
		}
	}

	@Test
	fun `cancelling while waiting for the distributor confirms nothing`() {
		server.enroll = { retry(afterMs = 10_000) }
		waits.cancelAfterPauses = 1
		val enrolled = enroller.enroll(enrollment) as Enrolled.Cancelled
		assertFalse(enrolled.confirmed)
		assertFalse(enrolled.leavesRecord)
	}

	@Test
	fun `cancelling while the confirmed record registers leaves it to unenroll`() {
		server.confirm = { registering() }
		server.lookup = { registering() }
		waits.cancelAfterPauses = 2
		val enrolled = enroller.enroll(enrollment) as Enrolled.Cancelled
		assertTrue(enrolled.confirmed)
		assertTrue(enrolled.leavesRecord)
	}

	@Test
	fun `a move proves the new endpoint and confirms it with the new keys`() {
		val enrolled = enroller.move(enrollment, moved, refusal) as Enrolled.Ready
		assertEquals(TOKEN, enrolled.fcmToken)
		assertEquals(
			listOf(
				"update https://up.example.net/a https://up.example.net/b",
				"confirm https://up.example.net/b $PROOF_CODE",
			),
			server.calls,
		)
	}

	@Test
	fun `a move the server no longer has a record for is reported as gone`() {
		server.update = { failed(ServerOutcome.Gone) }
		val enrolled = enroller.move(enrollment, moved, refusal) as Enrolled.Failed
		assertEquals(ServerOutcome.Gone, enrolled.outcome)
		assertFalse(enrolled.leavesRecord)
	}

	private val keys = RelayFixtures.boots[0].keys()
	private val otherKeys = RelayFixtures.boots[1].keys()
	private val attesting = FakeServer(attested = true)

	@Test
	fun `the proof keys of an enrollment stay as they were set`() {
		waits.proofKeys = setOf(otherKeys.relayKey)
		enroller.enroll(enrollment)
		assertEquals(setOf(otherKeys.relayKey), waits.proofKeys)
	}

	@Test
	fun `a move whose keys nobody judges is made without a look at them`() {
		waits.proofKeys = setOf(otherKeys.relayKey)
		server.update = { ServerReply(ServerOutcome.Done).under(keys) }
		val enrolled = enroller.move(enrollment, moved, refusal = null) as Enrolled.Ready
		assertNull(enrolled.keys)
		assertEquals(setOf(otherKeys.relayKey), waits.proofKeys)
	}

	@Test
	fun `an enrollment that may not be confirmed any more confirms nothing`() {
		val enrolled = RelayEnroller(server, waits) { false }.enroll(enrollment) as Enrolled.Cancelled
		assertFalse(enrolled.confirmed)
		assertFalse(enrolled.leavesRecord)
		assertEquals(listOf("enroll https://up.example.net/a"), server.calls)
	}

	@Test
	fun `a move waits for a proof of the server that took the update and confirms there`() {
		waits.proofKeys = setOf(otherKeys.relayKey, keys.relayKey)
		waits.signer = { keys.relayKey }
		val enrolled = RelayEnroller(attesting, waits).move(enrollment, moved, refusal = { null }) as Enrolled.Ready
		assertEquals(keys, enrolled.keys)
		assertEquals(setOf(keys.relayKey), waits.proofKeys)
	}

	@Test
	fun `a move is not confirmed with a proof of another server`() {
		waits.proofKeys = setOf(otherKeys.relayKey, keys.relayKey)
		waits.signer = { otherKeys.relayKey }
		assertEquals(Enrolled.ProofMissing, RelayEnroller(attesting, waits).move(enrollment, moved, refusal = { null }))
	}

	@Test
	fun `a move refused for its keys waits for no proof and fails with that refusal`() {
		for (refusal in listOf(ServerOutcome.KeysChanged, ServerOutcome.Retry(null))) {
			attesting.calls.clear()
			waits.proofKeys = setOf(otherKeys.relayKey)
			val failed = RelayEnroller(attesting, waits).move(enrollment, moved, refusal = { refusal.takeIf { _ -> it == keys } })
			assertEquals(refusal, (failed as Enrolled.Failed).outcome)
			assertFalse(failed.leavesRecord)
			assertEquals(1, attesting.calls.size)
			assertEquals(setOf(otherKeys.relayKey), waits.proofKeys)
		}
	}

	companion object {
		@JvmStatic
		@Parameterized.Parameters(name = "attested {0}")
		fun servers() = listOf(false, true)
	}
}
