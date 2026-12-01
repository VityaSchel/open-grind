package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test
import org.opengrind.push.relay.RelayFixtures.AUTH
import org.opengrind.push.relay.RelayFixtures.ENDPOINT
import org.opengrind.push.relay.RelayFixtures.P256DH
import org.opengrind.push.relay.RelayFixtures.SMALL_P256DH

class RelayEnrollmentTest {
	@Test
	fun `the connector's endpoint and keys are kept exactly as it gave them`() {
		val enrollment = RelayEnrollment.of(ENDPOINT, P256DH, AUTH)!!
		assertEquals(ENDPOINT, enrollment.to)
		assertEquals(P256DH, enrollment.p256dh)
		assertEquals(AUTH, enrollment.auth)
	}

	@Test
	fun `the same endpoint and keys are the same enrollment`() {
		assertEquals(RelayEnrollment.of(ENDPOINT, P256DH, AUTH), RelayEnrollment.of(ENDPOINT, P256DH, AUTH))
		assertEquals(
			RelayEnrollment.of(ENDPOINT, P256DH, AUTH).hashCode(),
			RelayEnrollment.of(ENDPOINT, P256DH, AUTH).hashCode(),
		)
	}

	@Test
	fun `a change to any one value is a different enrollment`() {
		val enrolled = RelayEnrollment.of(ENDPOINT, P256DH, AUTH)
		assertNotEquals(enrolled, RelayEnrollment.of("$ENDPOINT?up=1", P256DH, AUTH))
		assertNotEquals(enrolled, RelayEnrollment.of(ENDPOINT, SMALL_P256DH, AUTH))
		assertNotEquals(enrolled, RelayEnrollment.of(ENDPOINT, P256DH, "EBESExQVFhcYGRobHB0eHw"))
	}

	@Test
	fun `a key that is not unpadded base64url of a point on the curve is refused`() {
		val point = RelayFixtures.bytes(RelayFixtures.REFERENCE_PUBLIC)
		val offCurve = point.copyOf().also { it[64] = (it[64] + 1).toByte() }
		val keys = listOf(
			"",
			"$P256DH=",
			P256DH.dropLast(1),
			P256DH.replace('-', '+').replace('_', '/'),
			java.util.Base64.getUrlEncoder().withoutPadding().encodeToString(offCurve),
			java.util.Base64.getUrlEncoder().withoutPadding().encodeToString(point.copyOf(33)),
			" $P256DH",
		)
		for (key in keys) {
			assertNull(key, RelayEnrollment.of(ENDPOINT, key, AUTH))
		}
	}

	@Test
	fun `an auth secret that is not unpadded base64url of 16 bytes is refused`() {
		val secrets = listOf(
			"",
			"$AUTH==",
			AUTH.dropLast(1),
			AUTH + "A",
			AUTH.dropLast(1) + "x",
			"AAECAwQFBgcICQoLDA0OD+",
			"AAECAwQFBgcICQoLDA0ODw\n",
		)
		for (secret in secrets) {
			assertNull(secret, RelayEnrollment.of(ENDPOINT, P256DH, secret))
		}
	}

	@Test
	fun `an enrollment without an endpoint is refused`() {
		assertNull(RelayEnrollment.of("", P256DH, AUTH))
		assertNotNull(RelayEnrollment.of("https://a", P256DH, AUTH))
	}

	@Test
	fun `printing an enrollment never reveals its auth secret`() {
		val printed = RelayEnrollment.of(ENDPOINT, P256DH, AUTH).toString()
		assertFalse(printed, printed.contains(AUTH))
	}
}
