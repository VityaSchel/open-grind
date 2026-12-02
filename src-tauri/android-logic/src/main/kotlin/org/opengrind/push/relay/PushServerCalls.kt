package org.opengrind.push.relay

interface PushServerCalls {
	fun keys(): ServerReply

	fun check(pinned: RelayKey): ServerReply

	fun enroll(enrollment: RelayEnrollment): ServerReply

	fun confirm(enrollment: RelayEnrollment, code: String): ServerReply

	fun lookup(record: RelayRecord): ServerReply

	fun update(current: RelayEnrollment, next: RelayEnrollment): ServerReply

	fun unenroll(record: RelayRecord): ServerReply
}

interface AttestablePushServer : PushServerCalls {
	val attested: Boolean
}
