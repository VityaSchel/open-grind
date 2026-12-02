package org.opengrind.push

import android.content.Context
import org.opengrind.push.relay.RelayAlarmLog

object RelayAlarms {
	private const val PREFERENCES = "org.opengrind.push.alarm"

	fun log(context: Context) = RelayAlarmLog(
		store = SharedPreferenceStore(
			context.applicationContext.getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE),
		),
		lock = this,
	)
}
