package org.opengrind.voice

import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioRecordingConfiguration
import android.media.MediaRecorder
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.os.SystemClock
import androidx.annotation.MainThread
import java.nio.ByteBuffer
import java.util.concurrent.CopyOnWriteArraySet
import kotlin.concurrent.thread

internal class VoiceCapture private constructor(context: Context, private val session: Long) {
	private val microphone = Microphone(context)
	private val audio = context.getSystemService(AudioManager::class.java)
	@Volatile private var record: AudioRecord? = null

	private fun run() {
		try {
			Process.setThreadPriority(Process.THREAD_PRIORITY_AUDIO)
			val obstacle = obstacle()
			if (obstacle == null) capture() else end(obstacle)
		} catch (_: SecurityException) {
			end(CaptureEnd.BLOCKED)
		} catch (_: UnsupportedOperationException) {
			end(CaptureEnd.BUSY)
		} catch (_: Exception) {
			end(CaptureEnd.FAILED)
		} finally {
			live.remove(this)
			VoiceNative.nativeReleased(session)
			mainThread.post { if (live.isEmpty()) VoiceScreen.letTurnOff() }
		}
	}

	private fun obstacle(): CaptureEnd? = when {
		!VoiceScreen.isVisible -> CaptureEnd.HIDDEN
		!microphone.isPresent() -> CaptureEnd.NO_MICROPHONE
		!microphone.isPermitted() || microphone.isBlocked() -> CaptureEnd.BLOCKED
		microphone.isMuted() -> CaptureEnd.MUTED
		microphone.isInCall() -> CaptureEnd.BUSY
		else -> null
	}

	private fun capture() {
		val pcm = ByteBuffer.allocateDirect(READ_BYTES)
		if (!VoiceNative.isWanted(session, pcm)) return
		withOtherMediaPaused {
			val opened = open()
			val silencing = silencingCallback()
			record = opened
			try {
				watchSilencing(opened, silencing)
				if (!VoiceNative.isWanted(session, pcm)) return@withOtherMediaPaused
				opened.startRecording()
				when {
					opened.recordingState != AudioRecord.RECORDSTATE_RECORDING -> end(CaptureEnd.BUSY)
					!VoiceScreen.isVisible -> end(CaptureEnd.HIDDEN)
					else -> read(opened, pcm)
				}
			} finally {
				runCatching { opened.stop() }
				record = null
				unwatchSilencing(opened, silencing)
				opened.release()
				VoiceNative.wipe(session, pcm)
			}
		}
	}

	private fun read(opened: AudioRecord, pcm: ByteBuffer) {
		val gate = CaptureGate(startedAtMs = SystemClock.elapsedRealtime())
		while (true) {
			val bytes = opened.read(pcm, pcm.capacity(), AudioRecord.READ_NON_BLOCKING)
			if (bytes < 0) return end(CaptureEnd.ofReadError(bytes))
			val verdict = gate.verdict(nowMs = SystemClock.elapsedRealtime()) { isSilenced(opened) }
			val isWanted = when (verdict) {
				CaptureGate.Verdict.SILENCED -> return end(CaptureEnd.SILENCED)
				CaptureGate.Verdict.HOLD_BACK -> VoiceNative.isWanted(session, pcm)
				CaptureGate.Verdict.PASS_ON -> VoiceNative.nativePcm(session, pcm, bytes)
			}
			if (!isWanted) return
			if (bytes < pcm.capacity()) Thread.sleep(POLL_MS)
		}
	}

	private fun end(reason: CaptureEnd) {
		VoiceNative.nativeEnded(session, reason.code)
		record?.let { recording -> runCatching { recording.stop() } }
	}

	@SuppressLint("MissingPermission")
	private fun open(): AudioRecord {
		val smallest = AudioRecord.getMinBufferSize(
			SAMPLE_RATE,
			AudioFormat.CHANNEL_IN_MONO,
			AudioFormat.ENCODING_PCM_16BIT,
		)
		return AudioRecord.Builder()
			.setAudioSource(MediaRecorder.AudioSource.MIC)
			.setAudioFormat(
				AudioFormat.Builder()
					.setEncoding(AudioFormat.ENCODING_PCM_16BIT)
					.setSampleRate(SAMPLE_RATE)
					.setChannelMask(AudioFormat.CHANNEL_IN_MONO)
					.build(),
			)
			.setBufferSizeInBytes(maxOf(smallest * 2, HALF_A_SECOND_BYTES))
			.apply { if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) setPrivacySensitive(true) }
			.build()
	}

	private fun isSilenced(opened: AudioRecord): Boolean? =
		if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) false
		else opened.activeRecordingConfiguration?.isClientSilenced

	private fun silencingCallback() = object : AudioManager.AudioRecordingCallback() {
		override fun onRecordingConfigChanged(configs: List<AudioRecordingConfiguration>) {
			if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return
			val ours = record?.audioSessionId ?: return
			if (configs.any { it.clientAudioSessionId == ours && it.isClientSilenced }) end(CaptureEnd.SILENCED)
		}
	}

	private fun watchSilencing(opened: AudioRecord, callback: AudioManager.AudioRecordingCallback) {
		if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return
		opened.registerAudioRecordingCallback({ it.run() }, callback)
	}

	private fun unwatchSilencing(opened: AudioRecord, callback: AudioManager.AudioRecordingCallback) {
		if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return
		runCatching { opened.unregisterAudioRecordingCallback(callback) }
	}

	private fun withOtherMediaPaused(action: () -> Unit) {
		val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
			.setAudioAttributes(
				AudioAttributes.Builder()
					.setUsage(AudioAttributes.USAGE_MEDIA)
					.setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
					.build(),
			)
			.setOnAudioFocusChangeListener(::onFocusChange, mainThread)
			.build()
		audio.requestAudioFocus(focus)
		try {
			action()
		} finally {
			audio.abandonAudioFocusRequest(focus)
		}
	}

	private fun onFocusChange(change: Int) {
		if (change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) {
			end(CaptureEnd.INTERRUPTED)
		}
	}

	companion object {
		private const val SAMPLE_RATE = 16_000
		private const val BYTES_PER_SECOND = SAMPLE_RATE * 2
		private const val HALF_A_SECOND_BYTES = BYTES_PER_SECOND / 2
		private const val READ_BYTES = BYTES_PER_SECOND / 50
		private const val POLL_MS = 10L

		private val live = CopyOnWriteArraySet<VoiceCapture>()
		private val mainThread = Handler(Looper.getMainLooper())

		@MainThread
		fun start(context: Context, session: Long) {
			val capture = VoiceCapture(context.applicationContext, session)
			live.add(capture)
			VoiceScreen.keepOn()
			try {
				thread(name = "voice-capture") { capture.run() }
			} catch (e: Throwable) {
				live.remove(capture)
				if (live.isEmpty()) VoiceScreen.letTurnOff()
				throw e
			}
		}

		@MainThread
		fun endAll(reason: CaptureEnd) = live.forEach { it.end(reason) }
	}
}
