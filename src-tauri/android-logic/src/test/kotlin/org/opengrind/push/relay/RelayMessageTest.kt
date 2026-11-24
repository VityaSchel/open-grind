package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RelayMessageTest {
	private val relayKey = RelayFixtures.REFERENCE_PUBLIC

	private fun message(json: String) = RelayFixtures.unsigned(json).message()

	private fun resync(fcmToken: String, key: String = relayKey) =
		message("""{"type":"resync","ts":1793000000,"fcmToken":"$fcmToken","relayKey":"$key"}""")

	@Test
	fun `a push carries its timestamp in seconds and its data`() {
		val expected = RelayPush(1793000000, mapOf("body" to "hey"))
		assertEquals(expected, message(RelayFixtures.PUSH_JSON))
	}

	@Test
	fun `a push with empty data has no entries`() {
		val json = """{"type":"push","ts":1793000000,"data":{}}"""
		assertEquals(RelayPush(1793000000, emptyMap()), message(json))
	}

	@Test
	fun `data values that are not strings are skipped`() {
		val json = """{"type":"push","ts":1,"data":{"title":"Viktor","count":3,"none":null,""" +
			""""flag":true,"nested":{"a":"b"},"list":["x"]}}"""
		assertEquals(RelayPush(1, mapOf("title" to "Viktor")), message(json))
	}

	@Test
	fun `a timestamp beyond the 32-bit range is read whole`() {
		assertEquals(4102444800L, message("""{"type":"push","ts":4102444800,"data":{}}""")?.ts)
	}

	@Test
	fun `unknown fields are ignored`() {
		val json = """{"type":"push","ts":7,"data":{"body":"hey"},"extra":{"x":1},"fcmToken":"f:x"}"""
		assertEquals(RelayPush(7, mapOf("body" to "hey")), message(json))
	}

	@Test
	fun `a resync carries the new token and the relay key it was signed with`() {
		val message = message(RelayFixtures.RESYNC_JSON) as RelayResync
		assertEquals(1793000000L, message.ts)
		assertEquals("fid:APA91bX", message.fcmToken)
		assertEquals(RelayFixtures.referenceKey, message.relayKey)
	}

	@Test
	fun `a resync with an uppercase relay key reads as the same key`() {
		val message = resync("fid:x", relayKey.uppercase()) as RelayResync
		assertEquals(RelayFixtures.referenceKey, message.relayKey)
	}

	@Test
	fun `an unknown or missing type is not a message`() {
		assertNull(message("""{"type":"ping","ts":1,"data":{}}"""))
		assertNull(message("""{"type":"PUSH","ts":1,"data":{}}"""))
		assertNull(message("""{"ts":1,"data":{}}"""))
		assertNull(message("""{"type":1,"ts":1,"data":{}}"""))
	}

	@Test
	fun `malformed JSON is not a message`() {
		val documents = listOf(
			"",
			" ",
			"{",
			"}",
			"null",
			"[]",
			"""["push"]""",
			"\"push\"",
			"""{"type":"push","ts":1,"data":{}""",
			"\u0000",
		)
		for (json in documents) {
			assertNull(json, message(json))
		}
	}

	@Test
	fun `a missing or non-integer timestamp is not a message`() {
		val timestamps = listOf(
			null,
			"\"1793000000\"",
			"1793000000.5",
			"1.7e9",
			"true",
			"null",
			"99999999999999999999",
		)
		for (ts in timestamps) {
			val field = if (ts == null) "" else "\"ts\":$ts,"
			assertNull(ts, message("""{"type":"push",$field"data":{}}"""))
		}
	}

	@Test
	fun `a push without a data object is not a message`() {
		assertNull(message("""{"type":"push","ts":1}"""))
		assertNull(message("""{"type":"push","ts":1,"data":"body"}"""))
		assertNull(message("""{"type":"push","ts":1,"data":null}"""))
		assertNull(message("""{"type":"push","ts":1,"data":[]}"""))
	}

	@Test
	fun `a resync whose token Grindr would not accept is not a message`() {
		val tokens = listOf(
			"",
			"fid",
			":APA91bX",
			"fid:",
			"fid :APA91bX",
			"fid:APA 91",
			"fid:\\u00e9",
			"fid:\\n",
		)
		for (token in tokens) {
			assertNull(token, resync(token))
		}
	}

	@Test
	fun `a resync with a missing or non-string token is not a message`() {
		assertNull(message("""{"type":"resync","ts":1,"relayKey":"$relayKey"}"""))
		assertNull(message("""{"type":"resync","ts":1,"fcmToken":42,"relayKey":"$relayKey"}"""))
	}

	@Test
	fun `a resync with an invalid relay key is not a message`() {
		val offCurve = relayKey.dropLast(1) + if (relayKey.last() == '0') "1" else "0"
		val keys = listOf(
			"",
			relayKey.dropLast(2),
			"02" + relayKey.substring(2, 66),
			offCurve,
			"zz" + relayKey.drop(2),
		)
		for (key in keys) {
			assertNull(key, resync("fid:x", key))
		}
		assertNull(message("""{"type":"resync","ts":1,"fcmToken":"fid:x"}"""))
		assertNull(message("""{"type":"resync","ts":1,"fcmToken":"fid:x","relayKey":7}"""))
	}

	private fun proof(code: String) = message("""{"type":"proof","ts":1793000000,"code":"$code"}""")

	@Test
	fun `a proof carries its timestamp and its code exactly as the server wrote it`() {
		assertEquals(RelayProof(1793000000, RelayFixtures.PROOF_CODE), message(RelayFixtures.PROOF_JSON))
	}

	@Test
	fun `a proof code is the 22 unpadded base64url characters of 16 bytes`() {
		for (code in listOf("AAAAAAAAAAAAAAAAAAAAAA", "_____________________w", "AAECAwQFBgcICQoLDA0ODw")) {
			assertEquals(code, RelayProof(1793000000, code), proof(code))
		}
	}

	@Test
	fun `any other proof code makes the message invalid`() {
		val codes = listOf(
			"",
			"AAECAwQFBgcICQoLDA0OD",
			"AAECAwQFBgcICQoLDA0ODwA",
			"AAECAwQFBgcICQoLDA0ODw==",
			"AAECAwQFBgcICQoLDA0ODx",
			"AAECAwQFBgcICQoLDA0OD+",
			"AAECAwQFBgcICQoLDA0OD/",
			"AAECAwQFBgcICQoLDA0OD w",
			"000102030405060708090a0b0c0d0e0f",
			"AAECAwQFBgcICQoLDA0ODwAAECAwQFBgcICQoLDA0ODw",
		)
		for (code in codes) {
			assertNull(code, proof(code))
		}
	}

	@Test
	fun `a proof without a string code is not a message`() {
		assertNull(message("""{"type":"proof","ts":1}"""))
		assertNull(message("""{"type":"proof","ts":1,"code":42}"""))
		assertNull(message("""{"type":"proof","ts":1,"code":null}"""))
		assertNull(message("""{"type":"proof","ts":1,"code":["AAECAwQFBgcICQoLDA0ODw"]}"""))
	}

	@Test
	fun `a proof follows the same timestamp rules as a push and a resync`() {
		val code = RelayFixtures.PROOF_CODE
		val timestamps = listOf(
			null,
			"\"1793000000\"",
			"1793000000.5",
			"1.7e9",
			"true",
			"null",
			"99999999999999999999",
		)
		for (ts in timestamps) {
			val field = if (ts == null) "" else "\"ts\":$ts,"
			assertNull(ts, message("""{"type":"proof",$field"code":"$code"}"""))
		}
		assertEquals(4102444800L, message("""{"type":"proof","ts":4102444800,"code":"$code"}""")?.ts)
	}

	private fun alarmJson(reason: String) = """{"type":"alarm","ts":1793000000,"reason":$reason}"""

	private fun alarm(reason: String) = RelayAlarm(1793000000, reason)

	@Test
	fun `an alarm carries its timestamp and reason`() {
		for (reason in listOf("provider:unknown-digest", "decrypt:revoked", "policy:key")) {
			val parsed = message(alarmJson("\"$reason\""))
			assertEquals(alarm(reason), parsed)
			assertEquals(1793000000L, parsed?.ts)
		}
		assertEquals(alarm("a.b_c:d-e.0-9"), message(alarmJson("\"a.b_c:d-e.0-9\"")))
	}

	@Test
	fun `an alarm reason is one to 64 lowercase ascii bytes`() {
		val longest = "a".repeat(64)
		assertEquals(alarm(longest), message(alarmJson("\"$longest\"")))
		assertEquals(alarm("x"), message(alarmJson("\"x\"")))
	}

	@Test
	fun `an alarm with any other reason is not a message`() {
		val tooLong = "\"${"a".repeat(65)}\""
		val reasons = listOf(
			tooLong,
			"\"\"",
			"\"Provider:unknown\"",
			"\"policy key\"",
			"\"policy/key\"",
			"\"policé\"",
			"\"Alert\"",
			"\"policy:key\\n\"",
			"null",
			"42",
			"true",
			"[\"policy:key\"]",
		)
		for (reason in reasons) {
			assertNull(reason, message(alarmJson(reason)))
		}
		assertNull(message("""{"type":"alarm","ts":1793000000}"""))
	}

	@Test
	fun `an alarm without an integer timestamp is not a message`() {
		for (ts in listOf(null, "1793000000.5", "\"1793000000\"")) {
			val field = if (ts == null) "" else "\"ts\":$ts,"
			assertNull(ts, message("""{"type":"alarm",$field"reason":"policy:key"}"""))
		}
	}

	@Test
	fun `a reenroll carries only its timestamp`() {
		val parsed = message("""{"type":"reenroll","ts":1793000000}""")
		assertEquals(RelayReenroll(1793000000), parsed)
		assertEquals(1793000000L, parsed?.ts)
	}

	@Test
	fun `a reenroll ignores unknown fields`() {
		val json = """{"type":"reenroll","ts":7,"reason":"upgrade","data":{"x":"y"},"fcmToken":"f:x"}"""
		assertEquals(RelayReenroll(7), message(json))
	}

	@Test
	fun `a reenroll without an integer timestamp is not a message`() {
		for (ts in listOf("", "\"ts\":1793000000.5,", "\"ts\":\"1793000000\",", "\"ts\":null,", "\"ts\":true,")) {
			assertNull(ts, message("""{"type":"reenroll",$ts"x":1}"""))
		}
	}

	@Test
	fun `a message is fresh within an hour either way`() {
		val now = 1793000000L
		for (ts in listOf(now, now - 3600, now + 3600)) {
			assertTrue("$ts", isFresh(ts, now))
		}
		for (ts in listOf(now - 3601, now + 3601)) {
			assertFalse("$ts", isFresh(ts, now))
		}
	}

	@Test
	fun `freshness never overflows at the extremes`() {
		assertFalse(isFresh(Long.MIN_VALUE, Long.MAX_VALUE))
		assertFalse(isFresh(Long.MAX_VALUE, Long.MIN_VALUE))
		assertFalse(isFresh(Long.MIN_VALUE, 0))
		assertFalse(isFresh(0, Long.MAX_VALUE))
		assertTrue(isFresh(Long.MAX_VALUE, Long.MAX_VALUE))
		assertTrue(isFresh(Long.MIN_VALUE, Long.MIN_VALUE))
		assertTrue(isFresh(Long.MAX_VALUE - 3600, Long.MAX_VALUE))
		assertTrue(isFresh(Long.MIN_VALUE + 3600, Long.MIN_VALUE))
	}
}
