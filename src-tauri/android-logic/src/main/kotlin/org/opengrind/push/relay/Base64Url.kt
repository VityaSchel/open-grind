package org.opengrind.push.relay

import java.util.Base64

internal object Base64Url {
	private val decoder = Base64.getUrlDecoder()
	private val encoder = Base64.getUrlEncoder().withoutPadding()

	fun decodeCanonical(text: String, size: Int): ByteArray? {
		val bytes = try {
			decoder.decode(text)
		} catch (e: IllegalArgumentException) {
			return null
		}
		if (bytes.size != size || encoder.encodeToString(bytes) != text) return null
		return bytes
	}
}
