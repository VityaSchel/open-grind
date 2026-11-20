package org.opengrind.push.relay

import java.util.Objects

class RelayEnrollment private constructor(val to: String, val p256dh: String, val auth: String) {
	val record: RelayRecord
		get() = RelayRecord(p256dh, auth)

	override fun equals(other: Any?): Boolean =
		other is RelayEnrollment && other.to == to && other.p256dh == p256dh && other.auth == auth

	override fun hashCode(): Int = Objects.hash(to, p256dh, auth)

	override fun toString(): String = "RelayEnrollment(to=$to, p256dh=$p256dh)"

	companion object {
		private const val AUTH_SIZE = 16

		fun of(to: String, p256dh: String, auth: String): RelayEnrollment? {
			if (to.isEmpty()) return null
			val point = Base64Url.decodeCanonical(p256dh, P256.POINT_SIZE) ?: return null
			if (!P256.isUncompressedPoint(point)) return null
			if (Base64Url.decodeCanonical(auth, AUTH_SIZE) == null) return null
			return RelayEnrollment(to, p256dh, auth)
		}
	}
}

class RelayRecord(val p256dh: String, val auth: String) {
	override fun equals(other: Any?): Boolean = other is RelayRecord && other.p256dh == p256dh && other.auth == auth

	override fun hashCode(): Int = Objects.hash(p256dh, auth)

	override fun toString(): String = "RelayRecord(p256dh=$p256dh)"
}
