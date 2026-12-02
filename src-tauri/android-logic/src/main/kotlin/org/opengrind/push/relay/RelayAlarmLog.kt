package org.opengrind.push.relay

import org.opengrind.push.PreferenceStore

data class AlarmRecord(val reason: String, val ts: Long, val received: Long)

class RelayAlarmLog(private val store: PreferenceStore, private val lock: Any = Any()) {
	fun latest(): AlarmRecord? = synchronized(lock) {
		val reason = store.string(REASON) ?: return@synchronized null
		if (TS !in store || RECEIVED !in store) return@synchronized null
		AlarmRecord(reason, ts = store.long(TS, 0L), received = store.long(RECEIVED, 0L))
	}

	fun record(alarm: RelayAlarm, received: Long) {
		synchronized(lock) {
			val kept = latest()
			store.edit {
				putBoolean(UNSETTLED, true)
				if (kept == null || kept.ts <= alarm.ts) {
					putString(REASON, alarm.reason)
					putLong(TS, alarm.ts)
					putLong(RECEIVED, received)
				}
			}
		}
	}

	fun unsettled(): Boolean = synchronized(lock) { store.boolean(UNSETTLED, fallback = false) }

	fun settle() = synchronized(lock) { store.edit { remove(UNSETTLED) } }

	private companion object {
		const val REASON = "reason"
		const val TS = "ts"
		const val RECEIVED = "received"
		const val UNSETTLED = "unsettled"
	}
}
