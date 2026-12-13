package org.opengrind.push

import org.opengrind.push.relay.RelayEnrollment

class RelayCommitment(
	val server: String,
	val instance: String,
	val relayKeyHex: String,
	val vapidKey: String,
	val profileId: String,
	val fcmToken: String?,
	val enrollment: RelayEnrollment,
	val resyncTs: Long,
)

class OrphanedTokens(val profileId: String, val tokens: Set<String>)
