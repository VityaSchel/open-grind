package org.opengrind.voice

import android.content.Context

internal class RefusalMemory(private val context: Context) : MicrophonePermission.Memory {
	override var wasEverRefused: Boolean
		get() = preferences().getBoolean(WAS_EVER_REFUSED, false)
		set(value) {
			if (value != wasEverRefused) preferences().edit().putBoolean(WAS_EVER_REFUSED, value).apply()
		}

	private fun preferences() = context.getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE)

	private companion object {
		const val PREFERENCES = "org.opengrind.voice"
		const val WAS_EVER_REFUSED = "wasEverRefused"
	}
}
