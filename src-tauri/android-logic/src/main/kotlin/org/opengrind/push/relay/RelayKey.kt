package org.opengrind.push.relay

class RelayKey private constructor(private val uncompressed: ByteArray) {
	val hex: String = Hex.encode(uncompressed)

	fun bytes(): ByteArray = uncompressed.copyOf()

	override fun equals(other: Any?): Boolean =
		other is RelayKey && other.uncompressed.contentEquals(uncompressed)

	override fun hashCode(): Int = uncompressed.contentHashCode()

	companion object {
		fun ofHex(hex: String): RelayKey? {
			if (hex.length != P256.POINT_SIZE * 2) return null
			return Hex.decode(hex)?.let(::of)
		}

		fun of(bytes: ByteArray): RelayKey? =
			if (P256.isUncompressedPoint(bytes)) RelayKey(bytes.copyOf()) else null
	}
}
