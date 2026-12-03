package org.opengrind.voice

import android.app.Activity
import android.view.ViewGroup
import android.view.WindowManager
import androidx.annotation.MainThread

object VoiceScreen {
	private val presence = ScreenPresence<Activity>()

	val activity: Activity? get() = presence.visible

	val isVisible: Boolean get() = activity != null

	@MainThread
	fun onCreate(activity: Activity) {
		(activity.window.decorView as ViewGroup).addView(WindowWatch(activity))
	}

	@MainThread
	fun onStart(activity: Activity) = presence.onStart(activity)

	@MainThread
	fun onStop(activity: Activity) {
		if (presence.onStop(activity)) hide(activity)
	}

	@MainThread
	internal fun onWindowShown(activity: Activity) = presence.onWindowShown(activity)

	@MainThread
	internal fun onWindowHidden(activity: Activity) {
		if (presence.onWindowHidden(activity)) hide(activity)
	}

	@MainThread
	internal fun keepOn() {
		activity?.window?.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
	}

	@MainThread
	internal fun letTurnOff(activity: Activity? = this.activity) {
		activity?.window?.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
	}

	private fun hide(activity: Activity) {
		VoiceCapture.endAll(CaptureEnd.HIDDEN)
		VoiceNative.nativeHidden()
		letTurnOff(activity)
	}
}
