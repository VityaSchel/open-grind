package org.opengrind.push.relay

import org.opengrind.push.RelayOutcome

class RelayMaintenance(private val ledger: RelayLedger, private val server: PushServerCalls) {
	fun unenrollOrphans(): RelayOutcome {
		var retry = false
		for (record in ledger.orphanedRecords()) {
			when (server.unenroll(record).outcome) {
				is ServerOutcome.Retry -> retry = true
				ServerOutcome.Unverified -> Unit
				else -> ledger.recordUnenrolled(record)
			}
		}
		return if (retry) RelayOutcome.Failed else RelayOutcome.Done
	}
}
