package org.opengrind.voice

enum class MicrophoneState(val wire: String) {
	GRANTED("granted"),
	JUST_GRANTED("justGranted"),
	DECLINED("declined"),
	BLOCKED("blocked"),
	NO_MICROPHONE("noMicrophone"),
	MUTED("muted"),
	HIDDEN("hidden"),
}
