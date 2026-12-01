package org.opengrind.voice

import java.lang.ref.WeakReference

class ScreenPresence<Screen : Any> {
	private class Started<Screen>(val screen: WeakReference<Screen>, val isWindowShown: Boolean)

	@Volatile private var started: Started<Screen>? = null

	val visible: Screen? get() = started?.takeIf { it.isWindowShown }?.screen?.get()

	fun onStart(screen: Screen) {
		show(screen, isWindowShown = true)
	}

	fun onStop(screen: Screen): Boolean {
		val current = started?.screen?.get()
		if (current != null && current !== screen) return false
		started = null
		return true
	}

	fun onWindowShown(screen: Screen) {
		if (isCurrent(screen)) show(screen, isWindowShown = true)
	}

	fun onWindowHidden(screen: Screen): Boolean {
		if (!isCurrent(screen)) return false
		show(screen, isWindowShown = false)
		return true
	}

	private fun show(screen: Screen, isWindowShown: Boolean) {
		started = Started(WeakReference(screen), isWindowShown)
	}

	private fun isCurrent(screen: Screen) = started?.screen?.get() === screen
}
