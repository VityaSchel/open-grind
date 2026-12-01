package org.opengrind.voice

import java.nio.ByteBuffer

internal object VoiceNative {
	init {
		System.loadLibrary("open_grind_lib")
	}

	external fun nativePcm(session: Long, pcm: ByteBuffer, bytes: Int): Boolean
	external fun nativeEnded(session: Long, reason: Int)
	external fun nativeReleased(session: Long)
	external fun nativeHidden()

	fun isWanted(session: Long, pcm: ByteBuffer): Boolean =
		nativePcm(session = session, pcm = pcm, bytes = 0)

	fun wipe(session: Long, pcm: ByteBuffer) {
		isWanted(session, pcm)
	}
}
