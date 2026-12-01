package org.opengrind.push.relay

class ReenrollWake(
	private val ledger: RelayLedger,
	private val alarms: RelayAlarmLog,
	private val flow: ReenrollFlow,
	private val nowSeconds: () -> Long,
) {
	fun takes(envelope: SignedEnvelope): Boolean {
		val wake = envelope.message() as? RelayReenroll ?: return false
		if (!accepted(wake, envelope)) return true
		flow.woken()
		ledger.seenBefore(envelope.signatureHex())
		return true
	}

	private fun accepted(wake: RelayReenroll, envelope: SignedEnvelope): Boolean {
		val pinned = ledger.relayKey() ?: return false
		return isFresh(wake.ts, nowSeconds()) &&
			envelope.verifiedBy(pinned) &&
			!ledger.seen(envelope.signatureHex()) &&
			!alarms.unsettled()
	}
}
