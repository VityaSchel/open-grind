package org.opengrind.voice

import android.Manifest
import android.app.AppOpsManager
import android.content.Context
import android.content.pm.PackageManager
import android.media.AudioManager
import android.os.Process

internal class Microphone(private val context: Context) {
	private val audio = context.getSystemService(AudioManager::class.java)

	fun isPresent(): Boolean =
		MicrophoneDevices.canRecord(audio.getDevices(AudioManager.GET_DEVICES_INPUTS).map { it.type })

	fun isPermitted(): Boolean =
		context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

	fun isBlocked(): Boolean = recordingOp() == RecordingOp.REFUSED

	fun isMuted(): Boolean = audio.isMicrophoneMute || recordingOp() == RecordingOp.SILENCED

	fun isInCall(): Boolean =
		audio.mode == AudioManager.MODE_IN_CALL || audio.mode == AudioManager.MODE_IN_COMMUNICATION

	private fun recordingOp() = RecordingOp.of(
		context.getSystemService(AppOpsManager::class.java).checkOpNoThrow(
			AppOpsManager.OPSTR_RECORD_AUDIO,
			Process.myUid(),
			context.packageName,
		),
	)
}
