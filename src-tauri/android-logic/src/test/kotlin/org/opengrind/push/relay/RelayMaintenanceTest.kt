package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.opengrind.push.RelayBreak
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

	private val newEndpoint = RelayEnrollment.of("https://up.example.net/new", SMALL_P256DH, AUTH)!!

	private fun endpointChanged() {
		bench.pair("relay-a", token = "id:t0")
		ledger.endpointChanged("relay-a", newEndpoint)
	}

	@Test
	fun `a changed endpoint moves the record and keeps the Grindr token`() {
		endpointChanged()
		assertEquals(Upkeep.Done, maintenance.moveEndpoint(FakeWaits()))
		assertEquals(null, ledger.broken())
		assertEquals(newEndpoint, ledger.enrollment())
		assertEquals(null, ledger.nextEnrollment())
		assertEquals(FakeServer.TOKEN, ledger.fcmToken())
		assertEquals(
			listOf(
				"update https://push.example.net/up/relay-a https://up.example.net/new",
				"confirm https://up.example.net/new ${RelayFixtures.PROOF_CODE}",
			),
			server.calls,
		)
	}

	@Test
	fun `an endpoint move that cannot reach the server keeps the break for a later retry`() {
		endpointChanged()
		server.update = { retry() }
		assertEquals(Upkeep.Retry, maintenance.moveEndpoint(FakeWaits()))
		assertEquals(RelayBreak.EndpointChanged, ledger.broken())
		assertEquals(newEndpoint, ledger.nextEnrollment())
	}

	@Test
	fun `an endpoint move whose code never arrives is retried later`() {
		endpointChanged()
		assertEquals(Upkeep.Retry, maintenance.moveEndpoint(FakeWaits().apply { proof = null }))
		assertEquals(RelayBreak.EndpointChanged, ledger.broken())
	}

	@Test
	fun `an endpoint move tells the caller when the server fails verification`() {
		endpointChanged()
		server.update = { failed(ServerOutcome.Unverified) }
		assertEquals(Upkeep.Unverified, maintenance.moveEndpoint(FakeWaits()))
		assertEquals(RelayBreak.EndpointChanged, ledger.broken())
	}

	@Test
	fun `an endpoint move the server refuses turns into the break the app acts on`() {
		for ((outcome, expected) in listOf(
			ServerOutcome.Gone to RelayBreak.RecordGone,
			ServerOutcome.CredentialRejected to RelayBreak.CredentialRejected,
			ServerOutcome.DestinationRejected to RelayBreak.Unregistered,
			ServerOutcome.DestinationFull to RelayBreak.Unregistered,
			ServerOutcome.Refused to RelayBreak.Unregistered,
		)) {
			endpointChanged()
			server.update = { failed(outcome) }
			assertEquals(Upkeep.Done, maintenance.moveEndpoint(FakeWaits()))
			assertEquals(expected, ledger.broken())
			assertEquals(null, ledger.nextEnrollment())
		}
	}

	@Test
	fun `an endpoint change without Web Push keys stops Fast Mode instead`() {
		bench.pair("relay-a")
		ledger.endpointChanged("relay-a", next = null)
		assertEquals(Upkeep.Done, maintenance.moveEndpoint(FakeWaits()))
		assertEquals(RelayBreak.Unregistered, ledger.broken())
		assertEquals(emptyList<String>(), server.calls)
	}

	@Test
	fun `a pairing without a changed endpoint is left alone`() {
		bench.pair("relay-a")
		assertEquals(Upkeep.Done, maintenance.moveEndpoint(FakeWaits()))
		ledger.markBroken(RelayBreak.Unregistered, "relay-a")
		assertEquals(Upkeep.Done, maintenance.moveEndpoint(FakeWaits()))
		assertEquals(emptyList<String>(), server.calls)
	}

	@Test
	fun `a server failing verification keeps the record without hammering it`() {
		ledger.queueUnenroll(record)
		server.unenroll = { failed(ServerOutcome.Unverified) }
		assertEquals(RelayOutcome.Done, maintenance.unenrollOrphans())
		assertEquals(setOf(record), ledger.orphanedRecords())
	}
}
