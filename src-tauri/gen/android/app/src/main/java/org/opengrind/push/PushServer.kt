package org.opengrind.push

import android.content.Context
import org.opengrind.push.relay.AttestablePushServer
import org.opengrind.push.relay.RelayEnrollment
import org.opengrind.push.relay.RelayKey
import org.opengrind.push.relay.RelayRecord
import org.opengrind.push.relay.ServerReply
import org.opengrind.push.relay.StopGate

object PushServer {
	init {
		System.loadLibrary("open_grind_lib")
	}

	val url: String by lazy { nativeUrl() }

	fun calls(context: Context): AttestablePushServer = StopGate(NativeCalls, RelayUpkeep.killSwitch(context))

	private object NativeCalls : AttestablePushServer {
		override val attested: Boolean by lazy { nativeAttested() }

		override fun keys(): ServerReply = reply { nativeKeys() }

		override fun check(pinned: RelayKey): ServerReply = reply { nativeCheck(pinned.hex) }

		override fun enroll(enrollment: RelayEnrollment): ServerReply =
			reply { nativeEnroll(enrollment.to, enrollment.p256dh, enrollment.auth) }

		override fun confirm(enrollment: RelayEnrollment, code: String): ServerReply =
			reply { nativeConfirm(enrollment.to, enrollment.p256dh, enrollment.auth, code) }

		override fun lookup(record: RelayRecord): ServerReply = reply { nativeLookup(record.p256dh, record.auth) }

		override fun update(current: RelayEnrollment, next: RelayEnrollment): ServerReply = reply {
			nativeUpdate(current.to, current.p256dh, current.auth, next.to, next.p256dh, next.auth)
		}

		override fun unenroll(record: RelayRecord): ServerReply = reply { nativeUnenroll(record.p256dh, record.auth) }

		private fun reply(call: () -> String?): ServerReply = ServerReply.parse(runCatching(call).getOrNull())
	}

	private external fun nativeUrl(): String

	private external fun nativeAttested(): Boolean

	private external fun nativeKeys(): String?

	private external fun nativeCheck(relayKey: String): String?

	private external fun nativeEnroll(to: String, p256dh: String, auth: String): String?

	private external fun nativeConfirm(to: String, p256dh: String, auth: String, code: String): String?

	private external fun nativeLookup(p256dh: String, auth: String): String?

	private external fun nativeUpdate(
		to: String,
		p256dh: String,
		auth: String,
		newTo: String,
		newP256dh: String,
		newAuth: String,
	): String?

	private external fun nativeUnenroll(p256dh: String, auth: String): String?
}
