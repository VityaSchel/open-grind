package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Test
import org.opengrind.push.relay.RelayFixtures.P256DH
import org.opengrind.push.relay.RelayFixtures.REFERENCE_PUBLIC

class ServerReplyTest {
	@Test
	fun `every outcome code reads back as its own outcome`() {
		for ((code, expected) in listOf(
			0 to ServerOutcome.Done,
			1 to ServerOutcome.Retry(afterMs = null),
			2 to ServerOutcome.Unverified,
			3 to ServerOutcome.Gone,
			4 to ServerOutcome.CredentialRejected,
			5 to ServerOutcome.DestinationRejected,
			6 to ServerOutcome.DestinationFull,
			7 to ServerOutcome.Exists,
			8 to ServerOutcome.Refused,
			9 to ServerOutcome.KeysChanged,
			10 to ServerOutcome.Outdated,
		)) {
			assertEquals(expected, ServerReply.parse("""{"outcome":$code}""").outcome)
		}
	}

	@Test
	fun `a retry keeps the wait the server asked for`() {
		assertEquals(
			ServerOutcome.Retry(afterMs = 10_000),
			ServerReply.parse("""{"outcome":1,"retryAfterMs":10000}""").outcome,
		)
		assertEquals(
			ServerOutcome.Retry(afterMs = null),
			ServerReply.parse("""{"outcome":1,"retryAfterMs":-5}""").outcome,
		)
	}

	@Test
	fun `an unreadable answer is a refusal and never a verification failure`() {
		for (json in listOf(null, "", "nope", "{}", """{"outcome":"0"}""", """{"outcome":11}""", "[0]")) {
			assertSame(ServerReply.refused.outcome, ServerReply.parse(json).outcome)
		}
	}

	@Test
	fun `the keys carry the relay key and a VAPID point`() {
		val keys = ServerReply.parse("""{"outcome":0,"relayKey":"$REFERENCE_PUBLIC","vapidKey":"$P256DH"}""").keys
		assertEquals(RelayKey.ofHex(REFERENCE_PUBLIC), keys?.relayKey)
		assertEquals(P256DH, keys?.vapidKey)
	}

	@Test
	fun `keys with a VAPID value that is not a P-256 point are dropped`() {
		for (vapid in listOf("", "AAAA", P256DH.dropLast(1), "$P256DH=")) {
			assertNull(ServerReply.parse("""{"outcome":0,"relayKey":"$REFERENCE_PUBLIC","vapidKey":"$vapid"}""").keys)
		}
		assertNull(ServerReply.parse("""{"outcome":0,"relayKey":"04","vapidKey":"$P256DH"}""").keys)
	}

	@Test
	fun `a record state comes with the token only when it is registrable`() {
		val ready = ServerReply.parse("""{"outcome":0,"state":"ready","fcmToken":"fid:APA91bX"}""")
		assertEquals(RecordState.Ready, ready.state)
		assertEquals("fid:APA91bX", ready.fcmToken)
		assertNull(ServerReply.parse("""{"outcome":0,"state":"ready","fcmToken":"no colon"}""").fcmToken)
		assertEquals(RecordState.Registering, ServerReply.parse("""{"outcome":0,"state":"registering"}""").state)
		assertEquals(RecordState.Rejected, ServerReply.parse("""{"outcome":0,"state":"rejected"}""").state)
		assertNull(ServerReply.parse("""{"outcome":0,"state":"other"}""").state)
	}
}
