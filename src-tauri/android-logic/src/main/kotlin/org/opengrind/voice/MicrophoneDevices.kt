package org.opengrind.voice

object MicrophoneDevices {
	private const val WIRED_HEADSET = 3
	private const val USB_DEVICE = 11
	private const val USB_ACCESSORY = 12
	private const val DOCK = 13
	private const val BUILTIN_MIC = 15
	private const val USB_HEADSET = 22
	private const val DOCK_ANALOG = 31

	private val MICROPHONES = setOf(
		WIRED_HEADSET,
		USB_DEVICE,
		USB_ACCESSORY,
		DOCK,
		BUILTIN_MIC,
		USB_HEADSET,
		DOCK_ANALOG,
	)

	fun canRecord(inputTypes: Iterable<Int>): Boolean = inputTypes.any { it in MICROPHONES }
}
