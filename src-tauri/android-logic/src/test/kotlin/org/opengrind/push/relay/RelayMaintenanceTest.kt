package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.opengrind.push.RelayOutcome
import org.opengrind.push.relay.FakeServer.Companion.failed
import org.opengrind.push.relay.FakeServer.Companion.retry
import org.opengrind.push.relay.RelayFixtures.AUTH
import org.opengrind.push.relay.RelayFixtures.P256DH
import org.opengrind.push.relay.RelayFixtures.SMALL_P256DH

class RelayMaintenanceTest {
	private val bench = PairingBench()
	private val ledger = bench.ledger
	private val server = FakeServer()
	private val maintenance = RelayMaintenance(ledger, server)
	private val record = RelayRecord(P256DH, AUTH)
	private val other = RelayRecord(SMALL_P256DH, AUTH)

	@Test
	fun `a forgotten pairing is unenrolled with the stored credential`() {
		bench.pair("relay-a")
		assertTrue(ledger.forget())
		val sent = mutableListOf<RelayRecord>()
		server.unenroll = { candidate -> sent += candidate; ServerReply(ServerOutcome.Done) }
		assertEquals(RelayOutcome.Done, maintenance.unenrollOrphans())
		assertEquals(listOf(record), sent)
		assertEquals(emptySet<RelayRecord>(), ledger.orphanedRecords())
	}

	@Test
	fun `a record the server no longer knows or refuses counts as unenrolled`() {
		for (outcome in listOf(ServerOutcome.Gone, ServerOutcome.CredentialRejected, ServerOutcome.Refused)) {
			ledger.queueUnenroll(record)
			server.unenroll = { failed(outcome) }
			assertEquals(RelayOutcome.Done, maintenance.unenrollOrphans())
			assertEquals(emptySet<RelayRecord>(), ledger.orphanedRecords())
		}
	}

	@Test
	fun `an unreachable server keeps the record and asks for a retry`() {
		ledger.queueUnenroll(record)
		ledger.queueUnenroll(other)
		server.unenroll = { candidate -> if (candidate == record) retry(afterMs = 5_000) else ServerReply(ServerOutcome.Done) }
		assertEquals(RelayOutcome.Failed, maintenance.unenrollOrphans())
		assertEquals(setOf(record), ledger.orphanedRecords())
	}

	@Test
	fun `a server failing verification keeps the record without hammering it`() {
		ledger.queueUnenroll(record)
		server.unenroll = { failed(ServerOutcome.Unverified) }
		assertEquals(RelayOutcome.Done, maintenance.unenrollOrphans())
		assertEquals(setOf(record), ledger.orphanedRecords())
	}
}
