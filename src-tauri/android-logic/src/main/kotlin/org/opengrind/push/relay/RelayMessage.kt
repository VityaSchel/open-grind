package org.opengrind.push.relay

import org.json.JSONObject

sealed interface RelayMessage {
	val ts: Long

	companion object {
		private const val PROOF_CODE_SIZE = 16
		private const val ALARM_REASON_MAX_BYTES = 64
		private val ALARM_REASON_MARKS = setOf('.'.code, '_'.code, ':'.code, '-'.code)

		internal fun parse(json: ByteArray): RelayMessage? {
			val root = try {
				JSONObject(String(json, Charsets.UTF_8))
			} catch (e: Exception) {
				return null
			}
			val ts = wholeNumber(root.opt("ts")) ?: return null
			return when (root.opt("type")) {
				"push" -> (root.opt("data") as? JSONObject)?.let { RelayPush(ts, stringEntries(it)) }
				"resync" -> resync(ts, root)
				"proof" -> proof(ts, root)
				"alarm" -> alarm(ts, root)
				"reenroll" -> RelayReenroll(ts)
				else -> null
			}
		}

		private fun alarm(ts: Long, root: JSONObject): RelayAlarm? {
			val reason = (root.opt("reason") as? String)?.takeIf(::isAlarmReason) ?: return null
			return RelayAlarm(ts, reason)
		}

		private fun isAlarmReason(reason: String): Boolean {
			val bytes = reason.toByteArray(Charsets.UTF_8)
			return bytes.size in 1..ALARM_REASON_MAX_BYTES && bytes.all { isAlarmReasonByte(it.toInt()) }
		}

		private fun isAlarmReasonByte(byte: Int): Boolean =
			byte in 'a'.code..'z'.code || byte in '0'.code..'9'.code || byte in ALARM_REASON_MARKS

		private fun resync(ts: Long, root: JSONObject): RelayResync? {
			val fcmToken = (root.opt("fcmToken") as? String)
				?.takeIf(::isRegistrableToken)
				?: return null
			val relayKey = (root.opt("relayKey") as? String)?.let(RelayKey::ofHex) ?: return null
			return RelayResync(ts, fcmToken, relayKey)
		}

		private fun proof(ts: Long, root: JSONObject): RelayProof? {
			val code = (root.opt("code") as? String)
				?.takeIf { Base64Url.decodeCanonical(it, PROOF_CODE_SIZE) != null }
				?: return null
			return RelayProof(ts, code)
		}

		private fun wholeNumber(value: Any?): Long? = when (value) {
			is Int -> value.toLong()
			is Long -> value
			else -> null
		}

		private fun stringEntries(data: JSONObject): Map<String, String> = buildMap {
			for (key in data.keys()) {
				val value = data.opt(key) as? String ?: continue
				put(key, value)
			}
		}
	}
}

data class RelayPush(override val ts: Long, val data: Map<String, String>) : RelayMessage

class RelayResync(override val ts: Long, val fcmToken: String, val relayKey: RelayKey) : RelayMessage

data class RelayProof(override val ts: Long, val code: String) : RelayMessage

data class RelayAlarm(override val ts: Long, val reason: String) : RelayMessage

data class RelayReenroll(override val ts: Long) : RelayMessage

fun isFresh(ts: Long, nowSeconds: Long): Boolean {
	val distance = if (nowSeconds >= ts) (nowSeconds - ts).toULong() else (ts - nowSeconds).toULong()
	return distance <= RESYNC_SKEW_SECONDS.toULong()
}
