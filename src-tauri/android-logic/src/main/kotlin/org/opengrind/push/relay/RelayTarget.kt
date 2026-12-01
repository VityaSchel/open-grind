package org.opengrind.push.relay

data class RelayTarget(
	val instance: String,
	val profileId: String,
	val relayKey: RelayKey,
	val enrollment: RelayEnrollment,
)
