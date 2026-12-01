package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.opengrind.push.MemoryPreferences
import org.opengrind.push.RelayBreak
import org.opengrind.push.RelayOutcome
import org.opengrind.push.RelayStop
import org.opengrind.push.relay.FakeServer.Companion.failed
import org.opengrind.push.relay.FakeServer.Companion.ready
import org.opengrind.push.relay.FakeServer.Companion.retry
import org.opengrind.push.relay.RelayFixtures.AUTH
import org.opengrind.push.relay.RelayFixtures.P256DH
import org.opengrind.push.relay.RelayFixtures.SMALL_P256DH

class RelayMaintenanceTest {
	private val bench = PairingBench()
	private val ledger = bench.ledger
	private val server = FakeServer(attested = false)
	private val alarms = RelayAlarmLog(MemoryPreferences())
	private val maintenance = RelayMaintenance(ledger, server, alarms)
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
		for ((outcome, expected) in listOf(
			ServerOutcome.Unverified to Upkeep.Unverified,
			ServerOutcome.Outdated to Upkeep.Outdated,
		)) {
			endpointChanged()
			server.update = { failed(outcome) }
			assertEquals(expected, maintenance.moveEndpoint(FakeWaits()))
			assertEquals(RelayBreak.EndpointChanged, ledger.broken())
		}
	}

	@Test
	fun `an endpoint move the server refuses turns into the break the app acts on`() {
		for ((outcome, expected) in listOf(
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
	fun `a check passes the record lookup and adopts a token the server rotated`() {
		bench.pair("relay-a", token = "id:t0")
		server.lookup = { FakeServer.ready("id:t1") }
		assertEquals(Upkeep.Done, maintenance.check(force = true))
		assertEquals(listOf("check", "lookup"), server.calls)
		assertEquals("id:t1", ledger.fcmToken())
		assertEquals(null, ledger.broken())
	}

	@Test
	fun `a token is not adopted by a pairing that broke, was torn down, stopped or was replaced during the lookup`() {
		val undoing = listOf<() -> Unit>(
			{ ledger.markBroken(RelayBreak.DistributorGone, "relay-a") },
			{ ledger.endpointChanged("relay-a", newEndpoint) },
			{ ledger.retire() },
			{ ledger.beginStop(RelayStop.Unverified) },
			{ bench.pair("relay-b", token = "id:t0") },
		)
		for (undo in undoing) {
			bench.pair("relay-a", token = "id:t0")
			server.lookup = {
				undo()
				ready("id:t1")
			}
			assertEquals(Upkeep.Done, maintenance.check(force = true))
			assertEquals("id:t0", ledger.fcmToken())
			ledger.forget()
			ledger.endStop()
			ledger.takeStop()
		}
	}

	@Test
	fun `a check from opening the app runs at most every fifteen minutes`() {
		bench.pair("relay-a")
		assertEquals(Upkeep.Done, maintenance.check(force = false))
		server.calls.clear()
		bench.now += RelayMaintenance.CHECK_INTERVAL_SECONDS - 1
		assertEquals(Upkeep.Done, maintenance.check(force = false))
		assertEquals(emptyList<String>(), server.calls)
		bench.now += 1
		maintenance.check(force = false)
		assertEquals(listOf("check", "lookup"), server.calls)
	}

	@Test
	fun `an unreachable server is checked again on the next chance a minute later`() {
		bench.pair("relay-a")
		server.check = { retry(afterMs = 10_000) }
		assertEquals(Upkeep.Retry, maintenance.check(force = false))
		server.check = { ServerReply(ServerOutcome.Done) }
		bench.now += RelayMaintenance.CHECK_SPACING_SECONDS
		assertEquals(Upkeep.Done, maintenance.check(force = false))
	}

	@Test
	fun `only a verification failure asks for the kill switch`() {
		bench.pair("relay-a")
		for (outcome in listOf(ServerOutcome.Retry(null), ServerOutcome.Refused, ServerOutcome.Gone)) {
			server.check = { failed(outcome) }
			assertEquals(Upkeep.Retry, maintenance.check(force = true))
			bench.now += RelayMaintenance.CHECK_SPACING_SECONDS
		}
		server.check = { failed(ServerOutcome.Unverified) }
		assertEquals(Upkeep.Unverified, maintenance.check(force = true))
		server.check = { ServerReply(ServerOutcome.Done) }
		server.lookup = { failed(ServerOutcome.Unverified) }
		assertEquals(Upkeep.Unverified, maintenance.check(force = true))
	}

	@Test
	fun `a server image this build does not approve asks for the kill switch as outdated`() {
		bench.pair("relay-a")
		server.check = { failed(ServerOutcome.Outdated) }
		assertEquals(Upkeep.Outdated, maintenance.check(force = true))
		server.check = { ServerReply(ServerOutcome.Done) }
		server.lookup = { failed(ServerOutcome.Outdated) }
		assertEquals(Upkeep.Outdated, maintenance.check(force = true))
		assertEquals(null, ledger.broken())
	}

	@Test
	fun `server keys that changed break the pairing so the app enrolls again`() {
		bench.pair("relay-a")
		server.check = { failed(ServerOutcome.KeysChanged) }
		assertEquals(Upkeep.Done, maintenance.check(force = true))
		assertEquals(RelayBreak.RelayKeyChanged, ledger.broken())
		assertEquals(listOf("check"), server.calls)
	}

	@Test
	fun `a relay key change from a resync is cleared when the server still has the pinned key`() {
		bench.pair("relay-a")
		ledger.markBroken(RelayBreak.RelayKeyChanged, "relay-a")
		assertEquals(Upkeep.Done, maintenance.check(force = true))
		assertEquals(null, ledger.broken())
	}

	@Test
	fun `a record the server rejected breaks the pairing`() {
		for ((reply, expected) in listOf(
			ServerReply(ServerOutcome.Done, state = RecordState.Rejected) to RelayBreak.RecordGone,
			failed(ServerOutcome.CredentialRejected) to RelayBreak.CredentialRejected,
		)) {
			bench.pair("relay-a")
			server.lookup = { reply }
			assertEquals(Upkeep.Done, maintenance.check(force = true))
			assertEquals(expected, ledger.broken())
		}
	}

	private fun opens() = maintenance.check(force = false)

	private fun hourly() = maintenance.check(force = true)

	@Test
	fun `the fifteen minutes are not used up by a check that did not get through`() {
		assertEquals(15 * 60L, RelayMaintenance.CHECK_INTERVAL_SECONDS)
		bench.pair("relay-a")
		for (fail in listOf<() -> Unit>(
			{ server.check = { retry() } },
			{ server.check = { failed(ServerOutcome.Refused) } },
			{ server.lookup = { retry() } },
		)) {
			server.check = { ServerReply(ServerOutcome.Done) }
			server.lookup = { ready("id:t1") }
			bench.now += RelayMaintenance.CHECK_INTERVAL_SECONDS
			fail()
			assertEquals(Upkeep.Retry, opens())
			server.check = { ServerReply(ServerOutcome.Done) }
			server.lookup = { ready("id:t1") }
			bench.now += RelayMaintenance.CHECK_SPACING_SECONDS
			server.calls.clear()
			assertEquals(Upkeep.Done, opens())
			assertEquals(listOf("check", "lookup"), server.calls)
		}
	}

	@Test
	fun `opening the app over and over asks a healthy server once per fifteen minutes`() {
		bench.pair("relay-a")
		repeat(60 * 60) {
			opens()
			bench.now += 1
		}
		assertEquals(4, server.calls.count { it == "check" })
		assertEquals(4, server.calls.count { it == "lookup" })
	}

	@Test
	fun `opening the app over and over asks a failing server at most once a minute and no sooner than it asked`() {
		for ((reply, most) in listOf(retry() to 60, retry(afterMs = 5_000) to 60, retry(afterMs = 300_000) to 12)) {
			bench.pair("relay-a")
			ledger.forget()
			bench.pair("relay-a")
			bench.now += RelayMaintenance.CHECK_INTERVAL_SECONDS
			server.calls.clear()
			server.check = { reply }
			repeat(60 * 60) {
				opens()
				bench.now += 1
			}
			assertEquals(most, server.calls.size)
		}
	}

	@Test
	fun `the hourly check runs although the app checked a few minutes ago`() {
		bench.pair("relay-a")
		opens()
		server.calls.clear()
		bench.now += 5 * 60
		assertEquals(Upkeep.Done, hourly())
		assertEquals(listOf("check", "lookup"), server.calls)
	}

	@Test
	fun `opening the app and the hourly check at once run once, whichever comes first`() {
		for (order in listOf(listOf(::opens, ::hourly), listOf(::hourly, ::opens))) {
			bench.pair("relay-a")
			bench.now += RelayMaintenance.CHECK_INTERVAL_SECONDS
			server.calls.clear()
			order.forEach { it() }
			assertEquals(listOf("check", "lookup"), server.calls)
		}
	}

	@Test
	fun `an hourly check right after one that failed asks nothing and is tried again`() {
		bench.pair("relay-a")
		server.check = { retry() }
		opens()
		server.calls.clear()
		assertEquals(Upkeep.Retry, hourly())
		assertEquals(emptyList<String>(), server.calls)
		bench.now += RelayMaintenance.CHECK_SPACING_SECONDS
		server.check = { ServerReply(ServerOutcome.Done) }
		assertEquals(Upkeep.Done, hourly())
		assertEquals(listOf("check", "lookup"), server.calls)
	}

	@Test
	fun `a clock set back stops no check`() {
		bench.pair("relay-a")
		opens()
		bench.now -= PairingBench.DAY
		server.calls.clear()
		assertEquals(Upkeep.Done, opens())
		assertEquals(listOf("check", "lookup"), server.calls)
		server.check = { retry() }
		bench.now += PairingBench.DAY
		opens()
		bench.now -= 2 * PairingBench.DAY
		server.check = { ServerReply(ServerOutcome.Done) }
		server.calls.clear()
		assertEquals(Upkeep.Done, opens())
		assertEquals(listOf("check", "lookup"), server.calls)
	}

	@Test
	fun `a check whose endpoint move was put off is put off too`() {
		endpointChanged()
		server.update = { retry(afterMs = 300_000) }
		assertEquals(Upkeep.Retry, maintenance.moveEndpoint(FakeWaits()))
		assertTrue(ledger.checkPutOff())
		bench.now += 300
		assertFalse(ledger.checkPutOff())
	}

	@Test
	fun `a record the server lost breaks nothing and asks for a new enrollment`() {
		bench.pair("relay-a")
		server.lookup = { failed(ServerOutcome.Gone) }
		assertEquals(Upkeep.Gone, maintenance.check(force = true))
		assertNull(ledger.broken())
		assertNull(Upkeep.Gone.stop)
	}

	@Test
	fun `a record lost by a pairing that was replaced meanwhile asks for nothing`() {
		bench.pair("relay-a")
		server.lookup = {
			bench.pair("relay-b")
			failed(ServerOutcome.Gone)
		}
		assertEquals(Upkeep.Done, maintenance.check(force = true))
	}

	@Test
	fun `an endpoint move whose record is gone takes the new endpoint and asks for a new enrollment`() {
		endpointChanged()
		val next = ledger.nextEnrollment()
		server.update = { failed(ServerOutcome.Gone) }
		assertEquals(Upkeep.Gone, maintenance.moveEndpoint(FakeWaits()))
		assertNull(ledger.broken())
		assertEquals(next, ledger.enrollment())
		assertNull(ledger.nextEnrollment())
	}

	@Test
	fun `a second endpoint change during a move whose record is gone is moved to instead`() {
		endpointChanged()
		val later = RelayFixtures.enrollment(to = "https://up.example.net/later")
		server.update = {
			ledger.endpointChanged("relay-a", later)
			failed(ServerOutcome.Gone)
		}
		assertEquals(Upkeep.Done, maintenance.moveEndpoint(FakeWaits()))
		assertEquals(RelayBreak.EndpointChanged, ledger.broken())
		assertEquals(later, ledger.nextEnrollment())
	}

	@Test
	fun `an alarm not yet acted on holds every queued unenroll back`() {
		ledger.queueUnenroll(record)
		alarms.record(RelayAlarm(ts = PairingBench.NOW, reason = "policy:key"), received = PairingBench.NOW)
		assertEquals(RelayOutcome.Done, maintenance.unenrollOrphans())
		assertEquals(emptyList<String>(), server.calls)
	}

	@Test
	fun `an unenroll queued before an alarm is never sent, not even once the user pairs again`() {
		ledger.queueUnenroll(record)
		ledger.barUnenrolls()
		bench.pair("relay-b")
		assertEquals(RelayOutcome.Done, maintenance.unenrollOrphans())
		assertEquals(emptyList<String>(), server.calls)
	}

	@Test
	fun `an alarm while unenrolls are being sent stops the ones left`() {
		val second = RelayRecord(RelayFixtures.SMALL_P256DH, RelayFixtures.AUTH)
		for (raise in listOf<() -> Unit>(
			{ ledger.barUnenrolls() },
			{ alarms.record(RelayAlarm(ts = PairingBench.NOW, reason = "policy:key"), received = PairingBench.NOW) },
		)) {
			server.calls.clear()
			ledger.queueUnenroll(record)
			ledger.queueUnenroll(second)
			server.unenroll = {
				raise()
				ServerReply(ServerOutcome.Done)
			}
			assertEquals(RelayOutcome.Done, maintenance.unenrollOrphans())
			assertEquals(listOf("unenroll"), server.calls)
			bench.pair("relay-a")
			ledger.barUnenrolls()
			bench.pair("relay-a")
			alarms.settle()
		}
	}

	@Test
	fun `a server failing verification keeps the record without hammering it`() {
		for (outcome in listOf(ServerOutcome.Unverified, ServerOutcome.Outdated)) {
			ledger.queueUnenroll(record)
			server.unenroll = { failed(outcome) }
			assertEquals(RelayOutcome.Done, maintenance.unenrollOrphans())
			assertEquals(setOf(record), ledger.orphanedRecords())
		}
	}
}
