package org.opengrind.push.relay

import org.opengrind.push.RelayBreak

class RelayInbox(private val ledger: RelayLedger, private val attested: () -> Boolean) {
	fun take(envelope: SignedEnvelope, instance: String): RelayMessage? {
		if (ledger.broken() != null) return null
		val pinned = ledger.relayKey() ?: return null
		val message = envelope.message() ?: return null
		if (!envelope.verifiedBy(pinned)) {
			if (namesAnotherKey(message, envelope, pinned) && !attested()) {
				ledger.markBroken(RelayBreak.RelayKeyChanged, instance, relayKeyHex = pinned.hex)
			}
			return null
		}
		return message.takeUnless { ledger.seenBefore(envelope.signatureHex()) }
	}

	private fun namesAnotherKey(message: RelayMessage, envelope: SignedEnvelope, pinned: RelayKey): Boolean =
		message is RelayResync && message.relayKey != pinned && envelope.verifiedBy(message.relayKey)
}
