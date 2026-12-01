package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.opengrind.push.relay.FakeServer.Companion.TOKEN
import org.opengrind.push.relay.FakeServer.Companion.failed
import org.opengrind.push.relay.FakeServer.Companion.ready
import org.opengrind.push.relay.FakeServer.Companion.registering
import org.opengrind.push.relay.FakeServer.Companion.retry
import org.opengrind.push.relay.FakeServer.Companion.sequence
import org.opengrind.push.relay.RelayFixtures.PROOF_CODE

class RelayEnrollerTest {
	private val server = FakeServer(attested = false)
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
		val enrolled = enroller.move(enrollment, moved) as Enrolled.Ready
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
		val enrolled = enroller.move(enrollment, moved) as Enrolled.Failed
		assertEquals(ServerOutcome.Gone, enrolled.outcome)
		assertFalse(enrolled.leavesRecord)
	}
}
