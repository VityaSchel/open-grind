package org.opengrind.voice

import android.annotation.SuppressLint
import android.app.Activity
import android.view.View

@SuppressLint("ViewConstructor")
internal class WindowWatch(private val activity: Activity) : View(activity) {
	init {
		visibility = GONE
	}

	override fun onWindowVisibilityChanged(visibility: Int) {
		super.onWindowVisibilityChanged(visibility)
		if (visibility == VISIBLE) VoiceScreen.onWindowShown(activity) else VoiceScreen.onWindowHidden(activity)
	}
}
