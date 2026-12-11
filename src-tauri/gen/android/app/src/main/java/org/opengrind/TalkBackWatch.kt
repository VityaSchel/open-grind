package org.opengrind

import android.content.Context
import android.view.accessibility.AccessibilityManager
import android.webkit.JavascriptInterface

// Explore by touch is what takes the swipes away, whichever screen reader asks for it.
class TalkBackWatch(context: Context, private val onChange: (Boolean) -> Unit) {
	private val manager = context.getSystemService(AccessibilityManager::class.java)
	private val listener = AccessibilityManager.TouchExplorationStateChangeListener { onChange(it) }

	@JavascriptInterface fun running() = manager?.isTouchExplorationEnabled == true

	fun start() {
		manager?.addTouchExplorationStateChangeListener(listener)
	}

	fun stop() {
		manager?.removeTouchExplorationStateChangeListener(listener)
	}
}
