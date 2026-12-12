package org.opengrind.push

import app.tauri.plugin.Channel
import app.tauri.plugin.JSObject
import org.json.JSONObject

object PushEvents {
	private var sink: Channel? = null
	private var pendingDeeplink: String? = null

	@Synchronized
	fun listen(channel: Channel) {
		sink = channel
	}

	@Synchronized
	fun offerDeeplink(deeplink: String) {
		pendingDeeplink = deeplink
		send(deeplinkPending = true, tokenChanged = false, setupStage = null)
	}

	@Synchronized
	fun takeDeeplink(): String? = pendingDeeplink.also { pendingDeeplink = null }

	@Synchronized
	fun deeplinkPending(): Boolean = pendingDeeplink != null

	@Synchronized
	fun notifyTokenChanged() {
		send(deeplinkPending = false, tokenChanged = true, setupStage = null)
	}

	@Synchronized
	fun relaySetupReached(stage: RelaySetupStage) {
		send(deeplinkPending = false, tokenChanged = false, setupStage = stage)
	}

	private fun send(deeplinkPending: Boolean, tokenChanged: Boolean, setupStage: RelaySetupStage?) {
		sink?.send(
			JSObject().apply {
				put("deeplinkPending", deeplinkPending)
				put("tokenChanged", tokenChanged)
				put("setupStage", setupStage?.wire ?: JSONObject.NULL)
			},
		)
	}
}
