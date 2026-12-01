package org.opengrind.voice

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class MicrophoneDevicesTest {
	private companion object {
		const val TELEPHONY = 18

		val MICROPHONES = mapOf(
			"wired headset" to 3,
			"USB device" to 11,
			"USB accessory" to 12,
			"dock" to 13,
			"built-in microphone" to 15,
			"USB headset" to 22,
			"analog dock" to 31,
		)

		val OTHER_INPUTS = mapOf(
			"line in" to 5,
			"S/PDIF" to 6,
			"Bluetooth SCO" to 7,
			"Bluetooth A2DP" to 8,
			"HDMI" to 9,
			"HDMI ARC" to 10,
			"FM tuner" to 16,
			"TV tuner" to 17,
			"telephony" to TELEPHONY,
			"IP" to 20,
			"bus" to 21,
			"remote submix" to 25,
			"Bluetooth LE headset" to 26,
			"echo reference" to 28,
			"HDMI eARC" to 29,
			"an input of a future Android" to 999,
		)
	}

	@Test
	fun `a device without inputs has no microphone`() {
		assertFalse(MicrophoneDevices.canRecord(emptyList()))
	}

	@Test
	fun `inputs the user cannot speak into do not count as microphones`() {
		for ((name, type) in OTHER_INPUTS) {
			assertFalse(name, MicrophoneDevices.canRecord(listOf(type)))
		}
		assertFalse(MicrophoneDevices.canRecord(OTHER_INPUTS.values))
	}

	@Test
	fun `a microphone counts among inputs that are none`() {
		for ((name, type) in MICROPHONES) {
			assertTrue(name, MicrophoneDevices.canRecord(listOf(TELEPHONY, type)))
		}
	}
}
