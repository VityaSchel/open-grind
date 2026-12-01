package org.opengrind.push.relay

import org.opengrind.push.RelayBreak

enum class LiveUnder(val broken: RelayBreak? = null) {
	Pinned,
	Candidate,
	OtherRelayKey(RelayBreak.RelayKeyChanged),
	OtherVapidKey,
}
