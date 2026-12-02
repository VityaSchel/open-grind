package org.opengrind.push.relay

import org.json.JSONObject

sealed interface ServerOutcome {
	data object Done : ServerOutcome

	data class Retry(val afterMs: Long?) : ServerOutcome

	data object Unverified : ServerOutcome

	data object Outdated : ServerOutcome

	data object Paused : ServerOutcome

	data object Gone : ServerOutcome

	data object CredentialRejected : ServerOutcome

	data object DestinationRejected : ServerOutcome

	data object DestinationFull : ServerOutcome

	data object Exists : ServerOutcome

	data object Refused : ServerOutcome

	data object KeysChanged : ServerOutcome
}

enum class RecordState(val wire: String) {
	Registering("registering"),
	Ready("ready"),
	Rejected("rejected"),
}

data class ServerKeys(val relayKey: RelayKey, val vapidKey: String)

class ServerReply(
	val outcome: ServerOutcome,
	val keys: ServerKeys? = null,
	val state: RecordState? = null,
	val fcmToken: String? = null,
) {
	val answeredUnder: ServerKeys?
		get() = keys.takeUnless { outcome is ServerOutcome.Retry }

	companion object {
		const val DONE = 0
		const val RETRY = 1
		const val UNVERIFIED = 2
		const val GONE = 3
		const val CREDENTIAL_REJECTED = 4
		const val DESTINATION_REJECTED = 5
		const val DESTINATION_FULL = 6
		const val EXISTS = 7
		const val REFUSED = 8
		const val KEYS_CHANGED = 9
		const val OUTDATED = 10
		const val PAUSED = 11

		const val MAX_SERVER_WAIT_MS = 10L * 60L * 1000L

		val refused = ServerReply(ServerOutcome.Refused)

		fun parse(json: String?): ServerReply {
			val root = try {
				JSONObject(json ?: return refused)
			} catch (e: Exception) {
				return refused
			}
			val outcome = outcome(root) ?: return refused
			return ServerReply(
				outcome = outcome,
				keys = keys(root),
				state = (root.opt("state") as? String)?.let { wire -> RecordState.entries.firstOrNull { it.wire == wire } },
				fcmToken = (root.opt("fcmToken") as? String)?.takeIf(::isRegistrableToken),
			)
		}

		private fun outcome(root: JSONObject): ServerOutcome? = when (root.opt("outcome")) {
			DONE -> ServerOutcome.Done
			RETRY -> ServerOutcome.Retry(afterMs = serverWaitMs(root.opt("retryAfterMs")))
			UNVERIFIED -> ServerOutcome.Unverified
			GONE -> ServerOutcome.Gone
			CREDENTIAL_REJECTED -> ServerOutcome.CredentialRejected
			DESTINATION_REJECTED -> ServerOutcome.DestinationRejected
			DESTINATION_FULL -> ServerOutcome.DestinationFull
			EXISTS -> ServerOutcome.Exists
			REFUSED -> ServerOutcome.Refused
			KEYS_CHANGED -> ServerOutcome.KeysChanged
			OUTDATED -> ServerOutcome.Outdated
			PAUSED -> ServerOutcome.Paused
			else -> null
		}

		private fun serverWaitMs(value: Any?): Long? {
			val asked = when (value) {
				is Int -> value.toLong()
				is Long -> value
				is Number -> value.toDouble().toLong()
				else -> return null
			}
			return asked.takeIf { it > 0 }?.coerceAtMost(MAX_SERVER_WAIT_MS)
		}

		private fun keys(root: JSONObject): ServerKeys? {
			val relayKey = (root.opt("relayKey") as? String)?.let(RelayKey::ofHex) ?: return null
			val vapidKey = (root.opt("vapidKey") as? String)
				?.takeIf { key -> Base64Url.decodeCanonical(key, P256.POINT_SIZE)?.let(P256::isUncompressedPoint) == true }
				?: return null
			return ServerKeys(relayKey, vapidKey)
		}
	}
}
