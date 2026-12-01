package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.opengrind.push.RelayBreak
import org.opengrind.push.RelayCommitment
import org.opengrind.push.RelayStop
import org.opengrind.push.relay.PairingBench.Companion.DAY
import org.opengrind.push.relay.PairingBench.Companion.NOW
import org.opengrind.push.relay.PairingBench.Companion.OTHER_PROFILE
import org.opengrind.push.relay.PairingBench.Companion.PROFILE
import org.opengrind.push.relay.RelayFixtures.AUTH
import org.opengrind.push.relay.RelayFixtures.P256DH
import org.opengrind.push.relay.RelayFixtures.REFERENCE_PUBLIC
import org.opengrind.push.relay.RelayFixtures.SMALL_PUBLIC

class RelayLedgerTest {
	private val bench = PairingBench()
	private val ledger = bench.ledger

	@Test
	fun `a break meant for a superseded instance leaves the new pairing working`() {
		bench.pair("relay-a", key = REFERENCE_PUBLIC)
		bench.pair("relay-b", key = SMALL_PUBLIC)
		ledger.markBroken(RelayBreak.RelayKeyChanged, "relay-a", relayKeyHex = REFERENCE_PUBLIC)
		ledger.markBroken(RelayBreak.EndpointChanged, "relay-a")
		ledger.markBroken(RelayBreak.Unregistered, "relay-a")
		assertNull(ledger.broken())
	}

	@Test
	fun `a relay key change breaks the pairing only while the checked key is still pinned`() {
		bench.pair("relay-a", key = SMALL_PUBLIC)
		ledger.markBroken(RelayBreak.RelayKeyChanged, "relay-a", relayKeyHex = REFERENCE_PUBLIC)
		assertNull(ledger.broken())
		ledger.markBroken(RelayBreak.RelayKeyChanged, "relay-a", relayKeyHex = RelayKey.ofHex(SMALL_PUBLIC)!!.hex)
		assertEquals(RelayBreak.RelayKeyChanged, ledger.broken())
	}

	@Test
	fun `the first recorded break wins`() {
		bench.pair("relay-a")
		ledger.markBroken(RelayBreak.EndpointChanged, "relay-a")
		ledger.markBroken(RelayBreak.Unregistered, "relay-a")
		assertEquals(RelayBreak.EndpointChanged, ledger.broken())
	}

	@Test
	fun `a break needs a committed pairing`() {
		ledger.markBroken(RelayBreak.EndpointChanged, "relay-a")
		assertNull(ledger.broken())
		assertEquals(0, bench.store.writes)
	}

	@Test
	fun `an unknown stored break reads as unregistered`() {
		bench.store.values["broken"] = "gone-fishing"
		assertEquals(RelayBreak.Unregistered, ledger.broken())
	}

	@Test
	fun `a future-dated first resync blocks later token rotations only for the skew window`() {
		bench.pair("relay-a", token = "id:old", ts = NOW + 30 * DAY)
		assertFalse(ledger.acceptResync("relay-a", ts = NOW + 10, fcmToken = "id:soon"))
		assertTrue(ledger.acceptResync("relay-a", ts = NOW + RESYNC_SKEW_SECONDS + 5, fcmToken = "id:new"))
		assertEquals("id:new", ledger.fcmToken())
	}

	@Test
	fun `a future-dated accepted resync blocks later ones only for the skew window`() {
		bench.pair("relay-a", token = "id:a")
		assertTrue(ledger.acceptResync("relay-a", ts = NOW + 30 * DAY, fcmToken = "id:b"))
		assertTrue(ledger.acceptResync("relay-a", ts = NOW + RESYNC_SKEW_SECONDS + 5, fcmToken = "id:c"))
		assertEquals("id:c", ledger.fcmToken())
	}

	@Test
	fun `an older or repeated resync is still refused`() {
		bench.pair("relay-a", token = "id:a", ts = NOW)
		assertFalse(ledger.acceptResync("relay-a", ts = NOW - 5, fcmToken = "id:b"))
		assertFalse(ledger.acceptResync("relay-a", ts = NOW, fcmToken = "id:b"))
		assertEquals("id:a", ledger.fcmToken())
	}

	@Test
	fun `a resync for an instance that is no longer committed changes nothing`() {
		bench.pair("relay-a", token = "id:a")
		bench.pair("relay-b", token = "id:b")
		assertFalse(ledger.acceptResync("relay-a", ts = NOW + 10, fcmToken = "id:a2"))
		assertEquals("id:b", ledger.fcmToken())
	}

	@Test
	fun `a resync that rotates a registered token retires it for deletion`() {
		bench.pair("relay-a", token = "id:a")
		ledger.recordRegistered("id:a")
		assertTrue(ledger.acceptResync("relay-a", ts = NOW + 10, fcmToken = "id:b"))
		assertEquals(emptySet<String>(), ledger.registered())
		assertEquals(setOf("id:a"), ledger.pendingDelete())
		assertEquals(setOf("id:a", "id:b"), ledger.everyToken())
	}

	@Test
	fun `a replaced token stays tracked although its registration was never answered`() {
		bench.pair("relay-a", token = "id:a")
		assertTrue(ledger.acceptResync("relay-a", ts = NOW + 10, fcmToken = "id:b"))
		assertEquals(setOf("id:a"), ledger.pendingDelete())
		assertEquals(setOf("id:a", "id:b"), ledger.everyToken())
	}

	@Test
	fun `a token that comes back is no longer up for deletion`() {
		bench.pair("relay-a", token = "id:a")
		ledger.recordRegistered("id:a")
		ledger.acceptResync("relay-a", ts = NOW + 10, fcmToken = "id:b")
		ledger.acceptResync("relay-a", ts = NOW + 20, fcmToken = "id:a")
		assertEquals("id:a", ledger.fcmToken())
		assertEquals(setOf("id:b"), ledger.pendingDelete())
	}

	@Test
	fun `a token Grindr already deleted is not deleted again once replaced`() {
		bench.pair("relay-a", token = "id:a")
		ledger.recordRegistered("id:a")
		ledger.recordDeleted("id:a")
		ledger.acceptResync("relay-a", ts = NOW + 10, fcmToken = "id:b")
		assertEquals(emptySet<String>(), ledger.pendingDelete())
		assertEquals(setOf("id:b"), ledger.everyToken())
	}

	@Test
	fun `a pairing being torn down stays so until it ends, the app starts again or a new one begins`() {
		ledger.retire()
		assertFalse(ledger.retiring())
		bench.pair("relay-a")
		ledger.retire()
		assertTrue(ledger.retiring())
		ledger.unretire()
		assertFalse(ledger.retiring())
		ledger.retire()
		bench.pair("relay-b")
		assertFalse(ledger.retiring())
		ledger.retire()
		ledger.forget()
		assertFalse(ledger.retiring())
	}

	@Test
	fun `a registration is due until its token is registered and every retired one is deleted`() {
		assertFalse(ledger.registrationDue())
		bench.pair("relay-a", token = "id:a")
		assertTrue(ledger.registrationDue())
		ledger.recordRegistered("id:a")
		assertFalse(ledger.registrationDue())
		ledger.acceptResync("relay-a", ts = NOW + 10, fcmToken = "id:b")
		ledger.recordRegistered("id:b")
		assertTrue(ledger.registrationDue())
		ledger.retire()
		assertFalse(ledger.registrationDue())
		ledger.unretire()
		ledger.recordDeleted("id:a")
		assertFalse(ledger.registrationDue())
	}

	@Test
	fun `a new enrollment is committed only to the exact pairing it was made for`() {
		bench.pair("relay-a", token = "id:t0")
		val target = ledger.target()!!
		for (other in listOf(
			target.copy(instance = "relay-b"),
			target.copy(profileId = OTHER_PROFILE),
			target.copy(relayKey = RelayFixtures.smallKey),
			target.copy(enrollment = RelayFixtures.enrollment(to = "https://up.example.net/other")),
		)) {
			assertFalse("$other", ledger.reenrolled(other, "id:t1", proofTs = null))
			assertFalse("$other", ledger.serves(other))
		}
		assertEquals("id:t0", ledger.fcmToken())
		assertTrue(ledger.reenrolled(target, "id:t1", proofTs = null))
		assertEquals("id:t1", ledger.fcmToken())
	}

	@Test
	fun `a new enrollment is not committed to a pairing that ended or is ending meanwhile`() {
		for (end in listOf<() -> Unit>(
			{ ledger.markBroken(RelayBreak.EndpointChanged, "relay-a") },
			{ ledger.retire() },
			{ ledger.beginStop(RelayStop.Alarm) },
			{ ledger.forget() },
		)) {
			bench.pair("relay-a", token = "id:t0")
			val target = ledger.target()!!
			end()
			val token = ledger.fcmToken()
			assertFalse(ledger.reenrolled(target, "id:t1", proofTs = null))
			assertEquals(token, ledger.fcmToken())
		}
	}

	@Test
	fun `a check is put off for ten minutes at most, however long the server asks`() {
		bench.pair("relay-a")
		ledger.putOffCheck(PairingBench.DAY)
		assertTrue(ledger.checkPutOff())
		bench.now += 10 * 60 - 1
		assertTrue(ledger.checkPutOff())
		bench.now += 1
		assertFalse(ledger.checkPutOff())
	}

	@Test
	fun `a resync with the same token only advances the timestamp`() {
		bench.pair("relay-a", token = "id:a")
		ledger.recordRegistered("id:a")
		assertTrue(ledger.acceptResync("relay-a", ts = NOW + 10, fcmToken = "id:a"))
		assertEquals(setOf("id:a"), ledger.registered())
		assertEquals(emptySet<String>(), ledger.pendingDelete())
		assertFalse(ledger.acceptResync("relay-a", ts = NOW + 10, fcmToken = "id:a"))
	}

	@Test
	fun `a commit names the instance it supersedes`() {
		assertNull(bench.pair("relay-a"))
		assertNull(bench.pair("relay-a"))
		assertEquals("relay-a", bench.pair("relay-b"))
	}

	@Test
	fun `a commit retires every other undeleted token and starts the new pairing clean`() {
		bench.pair("relay-a", token = "id:t0")
		ledger.recordRegistered("id:t0")
		ledger.acceptResync("relay-a", ts = NOW + 10, fcmToken = "id:t1")
		ledger.recordRegistered("id:t1")
		ledger.seenBefore("ab")
		ledger.markBroken(RelayBreak.EndpointChanged, "relay-a")
		ledger.setSetupInstance("relay-b")
		bench.pair("relay-b", token = "id:t2")
		assertEquals(setOf("id:t0", "id:t1"), ledger.pendingDelete())
		assertEquals(emptySet<String>(), ledger.registered())
		assertNull(ledger.broken())
		assertNull(ledger.setupInstance())
		assertFalse(ledger.seenBefore("ab"))
		assertEquals("id:t2", ledger.fcmToken())
	}

	@Test
	fun `a commit keeps a token it pairs again out of the deletions`() {
		bench.pair("relay-a", token = "id:t0")
		ledger.recordRegistered("id:t0")
		bench.pair("relay-b", token = "id:t0")
		assertEquals(emptySet<String>(), ledger.pendingDelete())
	}

	@Test
	fun `a commit stores the pairing under the names existing installs read`() {
		bench.pair("relay-a", key = REFERENCE_PUBLIC, token = "id:t0", ts = NOW + 30 * DAY)
		assertEquals(
			mapOf(
				"instance" to "relay-a",
				"relay_key" to REFERENCE_PUBLIC,
				"vapid_key" to RelayFixtures.VAPID,
				"profile_id" to PROFILE,
				"fcm_token" to "id:t0",
				"pending_delete" to emptySet<String>(),
				"to" to "https://push.example.net/up/relay-a",
				"p256dh" to P256DH,
				"auth" to AUTH,
				"last_resync_ts" to NOW + RESYNC_SKEW_SECONDS,
			),
			bench.store.values,
		)
	}

	@Test
	fun `a pairing needs both an instance and a valid relay key`() {
		assertFalse(ledger.paired())
		bench.pair("relay-a", key = "04ff")
		assertFalse(ledger.paired())
		bench.pair("relay-a", key = SMALL_PUBLIC)
		assertTrue(ledger.paired())
		assertEquals(RelayKey.ofHex(SMALL_PUBLIC), ledger.relayKey())
		assertEquals(RelayFixtures.enrollment(to = "https://push.example.net/up/relay-a"), ledger.enrollment())
		assertEquals(PROFILE, ledger.profileId())
		assertEquals("relay-a", ledger.instance())
	}

	@Test
	fun `a commit replaces the enrolled endpoint and keys with the new ones`() {
		bench.pair("relay-a")
		bench.pair("relay-b")
		assertEquals(RelayFixtures.enrollment(to = "https://push.example.net/up/relay-b"), ledger.enrollment())
	}

	@Test
	fun `there is no enrollment before a commit or after a forget`() {
		assertNull(ledger.enrollment())
		bench.pair("relay-a")
		ledger.forget()
		assertNull(ledger.enrollment())
		assertFalse("to" in bench.store)
		assertFalse("p256dh" in bench.store)
		assertFalse("auth" in bench.store)
	}

	@Test
	fun `an enrollment with a missing or damaged value reads as none`() {
		bench.pair("relay-a")
		bench.store.values["auth"] = "not base64url"
		assertNull(ledger.enrollment())
		bench.store.values.remove("auth")
		assertNull(ledger.enrollment())
	}

	@Test
	fun `an endpoint the connector reports again unchanged matches the enrollment and any other value does not`() {
		bench.pair("relay-a")
		val enrolled = ledger.enrollment()
		assertEquals(enrolled, RelayEnrollment.of("https://push.example.net/up/relay-a", P256DH, AUTH))
		assertNotEquals(enrolled, RelayEnrollment.of("https://push.example.net/up/relay-b", P256DH, AUTH))
		assertNotEquals(enrolled, RelayEnrollment.of("https://push.example.net/up/relay-a", P256DH, "_____________________w"))
	}

	@Test
	fun `setup alternates between the two instances`() {
		assertEquals("relay-a", ledger.nextSetupInstance())
		bench.pair("relay-a")
		assertEquals("relay-b", ledger.nextSetupInstance())
		bench.pair("relay-b")
		assertEquals("relay-a", ledger.nextSetupInstance())
	}

	@Test
	fun `clearing a setup instance that was never set writes nothing`() {
		ledger.setSetupInstance(null)
		assertEquals(0, bench.store.writes)
		ledger.setSetupInstance("relay-b")
		assertEquals("relay-b", ledger.setupInstance())
		ledger.setSetupInstance(null)
		assertNull(ledger.setupInstance())
	}

	@Test
	fun `a signature is new once and repeated after that`() {
		bench.pair("relay-a")
		assertFalse(ledger.seenBefore("aa"))
		assertFalse(ledger.seenBefore("bb"))
		val writes = bench.store.writes
		assertTrue(ledger.seenBefore("aa"))
		assertEquals(writes, bench.store.writes)
		assertEquals("aa,bb", bench.store.values["seen"])
	}

	@Test
	fun `a registered token lands in registered when current and in pending delete otherwise`() {
		bench.pair("relay-a", token = "id:t1")
		ledger.recordRegistered("id:t1")
		ledger.recordRegistered("id:t0")
		assertEquals(setOf("id:t1"), ledger.registered())
		assertEquals(setOf("id:t0"), ledger.pendingDelete())
	}

	@Test
	fun `a registration without a pairing is not recorded`() {
		ledger.recordRegistered("id:t1")
		ledger.recordDeleted("id:t1")
		assertEquals(0, bench.store.writes)
	}

	@Test
	fun `deleting the current token marks it deleted until a registration starts`() {
		bench.pair("relay-a", token = "id:t1")
		ledger.recordRegistered("id:t1")
		ledger.recordDeleted("id:t1")
		assertEquals(emptySet<String>(), ledger.everyToken())
		ledger.registrationStarting("id:other")
		assertEquals(emptySet<String>(), ledger.everyToken())
		ledger.registrationStarting("id:t1")
		assertEquals(setOf("id:t1"), ledger.everyToken())
	}

	@Test
	fun `deleting a retired token drops it from the deletions`() {
		bench.pair("relay-a", token = "id:t0")
		ledger.recordRegistered("id:t0")
		bench.pair("relay-b", token = "id:t1")
		ledger.recordDeleted("id:t0")
		assertEquals(emptySet<String>(), ledger.pendingDelete())
		assertEquals(setOf("id:t1"), ledger.everyToken())
	}

	@Test
	fun `orphans from the same profile accumulate across forgets`() {
		bench.pair("relay-a", token = "id:t0")
		ledger.forget()
		bench.pair("relay-b", token = "id:t1")
		assertTrue(ledger.forget())
		assertEquals(setOf("id:t0", "id:t1"), ledger.orphans()?.tokens)
		assertTrue(ledger.forget())
		assertEquals(setOf("id:t0", "id:t1"), ledger.orphans()?.tokens)
	}

	@Test
	fun `orphans from another profile are replaced`() {
		bench.pair("relay-a", token = "id:t0", profileId = OTHER_PROFILE)
		ledger.forget()
		bench.pair("relay-b", token = "id:t1", profileId = PROFILE)
		ledger.forget()
		val orphans = ledger.orphans()
		assertEquals(PROFILE, orphans?.profileId)
		assertEquals(setOf("id:t1"), orphans?.tokens)
	}

	@Test
	fun `a token registered again is no longer an orphan`() {
		bench.pair("relay-a", token = "id:t0")
		ledger.forget()
		bench.pair("relay-b", token = "id:t0")
		ledger.recordRegistered("id:t0")
		assertNull(ledger.orphans())
		assertEquals(setOf("id:t0"), ledger.registered())
		assertFalse("orphaned_profile" in bench.store)
	}

	@Test
	fun `a deleted orphan leaves the others and the last one takes the profile with it`() {
		bench.pair("relay-a", token = "id:t0")
		bench.pair("relay-b", token = "id:t1")
		ledger.forget()
		ledger.orphanDeleted("id:t0", PROFILE)
		assertEquals(setOf("id:t1"), ledger.orphans()?.tokens)
		val writes = bench.store.writes
		ledger.orphanDeleted("id:unknown", PROFILE)
		ledger.orphanDeleted("id:t1", OTHER_PROFILE)
		assertEquals(writes, bench.store.writes)
		assertTrue(ledger.orphaned("id:t1", PROFILE))
		assertFalse(ledger.orphaned("id:t1", OTHER_PROFILE))
		ledger.orphanDeleted("id:t1", PROFILE)
		assertNull(ledger.orphans())
		assertEquals(setOf("orphaned_records"), bench.store.values.keys)
	}

	@Test
	fun `dropping orphans clears them and keeps the pairing`() {
		bench.pair("relay-a", token = "id:t0")
		ledger.forget()
		bench.pair("relay-b", token = "id:t1")
		ledger.dropOrphans(ofProfile = OTHER_PROFILE)
		assertEquals(setOf("id:t0"), ledger.orphans()?.tokens)
		ledger.dropOrphans()
		assertNull(ledger.orphans())
		assertTrue(ledger.paired())
		val writes = bench.store.writes
		ledger.dropOrphans()
		assertEquals(writes, bench.store.writes)
	}

	@Test
	fun `forgetting keeps the enrolled credential until the server unenrolls it`() {
		bench.pair("relay-a")
		ledger.forget()
		val record = RelayRecord(P256DH, AUTH)
		assertEquals(setOf(record), ledger.orphanedRecords())
		ledger.dropOrphans()
		assertEquals(setOf(record), ledger.orphanedRecords())
		assertTrue(ledger.orphansPending())
		ledger.recordUnenrolled(record)
		assertFalse(ledger.orphansPending())
		assertTrue(bench.store.values.isEmpty())
	}

	@Test
	fun `a record queued twice is unenrolled once`() {
		val record = RelayRecord(P256DH, AUTH)
		ledger.queueUnenroll(record)
		val writes = bench.store.writes
		ledger.queueUnenroll(record)
		assertEquals(writes, bench.store.writes)
		assertEquals(setOf(record), ledger.orphanedRecords())
	}

	@Test
	fun `a new endpoint is kept until the server moves the record to it`() {
		bench.pair("relay-a", token = "id:t0")
		val next = RelayFixtures.enrollment(to = "https://up.example.net/next")
		ledger.endpointChanged("relay-a", next)
		assertEquals(RelayBreak.EndpointChanged, ledger.broken())
		assertEquals(next, ledger.nextEnrollment())
		val newer = RelayFixtures.enrollment(to = "https://up.example.net/newer")
		ledger.endpointChanged("relay-a", newer)
		assertEquals(newer, ledger.nextEnrollment())
		assertFalse(ledger.endpointMoved("relay-a", next, fcmToken = null))
		assertTrue(ledger.endpointMoved("relay-a", newer, fcmToken = "id:t0"))
		assertNull(ledger.broken())
		assertEquals(newer, ledger.enrollment())
		assertNull(ledger.nextEnrollment())
		assertEquals("id:t0", ledger.fcmToken())
	}

	@Test
	fun `a move is stored only for the pairing still moving to that endpoint`() {
		bench.pair("relay-a", token = "id:t0")
		val next = RelayFixtures.enrollment(to = "https://up.example.net/next")
		ledger.endpointChanged("relay-a", next)
		ledger.clearBreak("relay-a", RelayBreak.EndpointChanged)
		assertFalse(ledger.endpointMoved("relay-a", next, fcmToken = "id:t1"))
		bench.pair("relay-b", token = "id:t0")
		ledger.endpointChanged("relay-b", next)
		assertFalse(ledger.endpointMoved("relay-a", next, fcmToken = "id:t1"))
		assertEquals(RelayBreak.EndpointChanged, ledger.broken())
		assertEquals(next, ledger.nextEnrollment())
		assertEquals("id:t0", ledger.fcmToken())
	}

	@Test
	fun `an endpoint change never hides a break the app must act on`() {
		bench.pair("relay-a")
		ledger.markBroken(RelayBreak.AccountChanged, "relay-a")
		ledger.endpointChanged("relay-a", RelayFixtures.enrollment(to = "https://up.example.net/next"))
		assertEquals(RelayBreak.AccountChanged, ledger.broken())
		assertNull(ledger.nextEnrollment())
		ledger.endpointChanged("relay-b", RelayFixtures.enrollment(to = "https://up.example.net/next"))
		assertNull(ledger.nextEnrollment())
	}

	@Test
	fun `a moved record that comes back with a new token retires the registered one`() {
		bench.pair("relay-a", token = "id:t0")
		ledger.recordRegistered("id:t0")
		val next = RelayFixtures.enrollment(to = "https://up.example.net/next")
		ledger.endpointChanged("relay-a", next)
		assertTrue(ledger.endpointMoved("relay-a", next, fcmToken = "id:t1"))
		assertEquals("id:t1", ledger.fcmToken())
		assertEquals(setOf("id:t0"), ledger.pendingDelete())
	}

	@Test
	fun `a break is replaced or cleared only while it is the one expected`() {
		bench.pair("relay-a")
		ledger.markBroken(RelayBreak.RelayKeyChanged, "relay-a")
		ledger.replaceBreak("relay-a", from = RelayBreak.EndpointChanged, to = RelayBreak.Unregistered)
		assertEquals(RelayBreak.RelayKeyChanged, ledger.broken())
		ledger.clearBreak("relay-a", RelayBreak.AccountChanged)
		assertEquals(RelayBreak.RelayKeyChanged, ledger.broken())
		ledger.clearBreak("relay-a", RelayBreak.RelayKeyChanged)
		assertNull(ledger.broken())
	}

	@Test
	fun `a token adopted from the server replaces the stored one once`() {
		bench.pair("relay-a", token = "id:t0")
		ledger.recordRegistered("id:t0")
		val target = ledger.target()!!
		val writes = bench.store.writes
		assertFalse(ledger.adoptToken(target, "id:t0"))
		assertFalse(ledger.adoptToken(target.copy(instance = "relay-b"), "id:t1"))
		assertEquals(writes, bench.store.writes)
		assertTrue(ledger.adoptToken(target, "id:t1"))
		assertEquals("id:t1", ledger.fcmToken())
		assertEquals(setOf("id:t0"), ledger.pendingDelete())
	}

	@Test
	fun `forgetting after a failed verification keeps no credential for that server`() {
		for (stop in RelayStop.entries) {
			bench.pair("relay-a")
			ledger.forget(stop)
			assertEquals(emptySet<RelayRecord>(), ledger.orphanedRecords())
		}
	}

	@Test
	fun `the stop notice outlives the pairing, keeps its reason and is shown once`() {
		for (stop in RelayStop.entries) {
			bench.pair("relay-a")
			val writes = bench.store.writes
			ledger.forget(stop)
			assertEquals(1, bench.store.writes - writes)
			assertEquals(stop, ledger.takeStop())
			assertNull(ledger.takeStop())
		}
	}

	@Test
	fun `the stop notice outlives turning Fast Mode off before it is shown`() {
		for (stop in RelayStop.entries) {
			bench.pair("relay-a")
			ledger.forget(stop)
			ledger.forget()
			bench.pair("relay-a")
			ledger.forget()
			assertEquals(stop, ledger.takeStop())
		}
	}

	@Test
	fun `barring unenrolls drops the queued ones and takes no more until the next pairing`() {
		val queued = RelayFixtures.enrollment().record
		ledger.queueUnenroll(queued)
		ledger.barUnenrolls()
		assertEquals(emptySet<RelayRecord>(), ledger.orphanedRecords())
		assertFalse(ledger.orphansPending())

		ledger.queueUnenroll(queued)
		ledger.forget()
		ledger.dropOrphans()
		ledger.queueUnenroll(queued)
		assertEquals(emptySet<RelayRecord>(), ledger.orphanedRecords())

		bench.pair("relay-a")
		assertEquals(emptySet<RelayRecord>(), ledger.orphanedRecords())
		ledger.forget()
		assertEquals(setOf(RelayFixtures.enrollment().record), ledger.orphanedRecords())
	}

	@Test
	fun `an unfinished stop outlives the pairing it stops and ends with the next one`() {
		for (stop in RelayStop.entries) {
			bench.pair("relay-a")
			ledger.beginStop(stop)
			ledger.forget(stop)
			ledger.dropOrphans()
			assertEquals(stop, ledger.unfinishedStop())
			ledger.endStop()
			assertNull(ledger.unfinishedStop())

			ledger.beginStop(stop)
			bench.pair("relay-a")
			assertNull(ledger.unfinishedStop())
		}
	}

	@Test
	fun `turning Fast Mode off while a failed check's stop is unfinished keeps that server's credential`() {
		for (stop in listOf(RelayStop.Unverified, RelayStop.Outdated)) {
			bench.pair("relay-a")
			ledger.beginStop(stop)
			ledger.forget()
			assertEquals(emptySet<RelayRecord>(), ledger.orphanedRecords())
			assertEquals(stop, ledger.takeStop())
			assertEquals(stop, ledger.unfinishedStop())
			ledger.endStop()
		}
	}

	@Test
	fun `turning Fast Mode off while unenrolls are barred queues nothing`() {
		bench.pair("relay-a")
		ledger.barUnenrolls()
		ledger.forget()
		assertEquals(emptySet<RelayRecord>(), ledger.orphanedRecords())
		assertEquals(setOf("id:t1"), ledger.orphans()?.tokens)
		assertNull(ledger.takeStop())
	}

	@Test
	fun `turning Fast Mode off with nothing stopped or barred still queues the unenroll`() {
		bench.pair("relay-a")
		ledger.forget()
		assertEquals(setOf(RelayFixtures.enrollment().record), ledger.orphanedRecords())
		assertNull(ledger.takeStop())
	}

	@Test
	fun `the user turning Fast Mode off leaves no stop notice`() {
		bench.pair("relay-a")
		ledger.forget()
		assertNull(ledger.takeStop())
	}

	@Test
	fun `a check is recorded only for a pairing`() {
		assertTrue(ledger.checkDue(1))
		ledger.recordChecked()
		assertTrue(ledger.checkDue(1))
		bench.pair("relay-a")
		ledger.recordChecked()
		assertFalse(ledger.checkDue(1))
		bench.now += 1
		assertTrue(ledger.checkDue(1))
		ledger.recordChecked()
		ledger.putOffCheck(60)
		bench.pair("relay-b")
		assertTrue(ledger.checkDue(1))
		assertFalse(ledger.checkPutOff())
	}

	@Test
	fun `a pairing can commit before the server has a token`() {
		ledger.commit(
			RelayCommitment(
				instance = "relay-a",
				relayKeyHex = REFERENCE_PUBLIC,
				vapidKey = RelayFixtures.VAPID,
				profileId = PROFILE,
				fcmToken = null,
				enrollment = RelayFixtures.enrollment(),
				resyncTs = NOW,
			),
		)
		assertTrue(ledger.paired())
		assertNull(ledger.fcmToken())
		assertTrue(ledger.acceptResync("relay-a", ts = NOW + 1, fcmToken = "id:t1"))
		assertEquals("id:t1", ledger.fcmToken())
	}

	@Test
	fun `the VAPID key lasts as long as the pairing it was registered with`() {
		bench.pair("relay-a")
		assertEquals(RelayFixtures.VAPID, ledger.vapidKey())
		ledger.forget()
		assertNull(ledger.vapidKey())
	}

	private val candidate = RelayFixtures.boots[1].relayKey
	private val stranger = RelayFixtures.boots[2].relayKey

	private fun nominated(): RelayTarget {
		bench.pair("relay-a")
		val target = ledger.target()!!
		assertTrue(ledger.nominate(target, candidate))
		return target
	}

	@Test
	fun `a candidate is stored beside the pin and changes nothing else`() {
		bench.pair("relay-a")
		val before = bench.store.values.toMap()
		assertTrue(ledger.nominate(ledger.target()!!, candidate))
		assertEquals(before + ("candidate_relay_key" to candidate.hex), bench.store.values)
		val writes = bench.store.writes
		assertTrue(ledger.nominate(ledger.target()!!, candidate))
		assertEquals(writes, bench.store.writes)
		assertEquals(setOf(RelayKey.ofHex(REFERENCE_PUBLIC)!!, candidate), ledger.proofKeys())
	}

	@Test
	fun `a candidate of a later restart replaces the one stored`() {
		val target = nominated()
		assertTrue(ledger.nominate(target, stranger))
		assertEquals(stranger, ledger.candidate())
	}

	@Test
	fun `a pairing that is no longer served takes no candidate and keeps the one it has`() {
		for (undo in listOf<() -> Unit>(
			{ ledger.markBroken(RelayBreak.EndpointChanged, "relay-a") },
			{ ledger.retire() },
			{ ledger.beginStop(RelayStop.Unverified) },
		)) {
			val target = nominated()
			undo()
			assertFalse(ledger.nominate(target, stranger))
			ledger.dropCandidate(target, unless = stranger)
			assertEquals(candidate, ledger.candidate())
			assertFalse(ledger.reenrolled(target, "id:t2", proofTs = null, repinned = candidate))
			assertFalse(ledger.adoptToken(target, "id:t2", repinned = candidate))
			assertFalse(ledger.adoptToken(target, "id:t2"))
			assertEquals("id:t1", ledger.fcmToken())
			ledger.forget()
			ledger.endStop()
		}
		val target = nominated()
		bench.pair("relay-b")
		assertFalse(ledger.nominate(target, stranger))
		assertNull(ledger.candidate())
	}

	@Test
	fun `only the stored candidate is ever pinned`() {
		val target = nominated()
		val before = bench.store.values.toMap()
		assertFalse(ledger.reenrolled(target, "id:t2", proofTs = null, repinned = stranger))
		assertFalse(ledger.adoptToken(target, "id:t2", repinned = stranger))
		assertFalse(ledger.adoptToken(target.copy(instance = "relay-b"), "id:t2", repinned = candidate))
		assertEquals(before, bench.store.values)
		val next = RelayFixtures.enrollment(to = "https://up.example.net/next")
		ledger.endpointChanged("relay-a", next)
		assertFalse(ledger.endpointMoved("relay-a", next, "id:t2", repinned = stranger))
		assertEquals(next, ledger.nextEnrollment())
		assertEquals(RelayKey.ofHex(REFERENCE_PUBLIC), ledger.relayKey())
	}

	@Test
	fun `pinning the candidate takes one write with its token`() {
		val next = RelayFixtures.enrollment(to = "https://up.example.net/next")
		val unmoved = { _: RelayTarget -> }
		val moving = { _: RelayTarget -> ledger.endpointChanged("relay-a", next) }
		for ((before, pin) in listOf<Pair<(RelayTarget) -> Unit, (RelayTarget) -> Boolean>>(
			unmoved to { ledger.reenrolled(it, "id:t2", proofTs = null, repinned = candidate) },
			unmoved to { ledger.adoptToken(it, "id:t2", repinned = candidate) },
			moving to { ledger.endpointMoved("relay-a", next, "id:t2", repinned = candidate) },
		)) {
			val target = nominated()
			before(target)
			val writes = bench.store.writes
			assertTrue(pin(target))
			assertEquals(writes + 1, bench.store.writes)
			assertEquals(candidate, ledger.relayKey())
			assertEquals("id:t2", ledger.fcmToken())
			assertEquals(setOf("id:t1"), ledger.pendingDelete())
			assertNull(ledger.candidate())
			assertNull(ledger.broken())
		}
	}

	@Test
	fun `a token alone leaves the pin and the candidate as they are`() {
		val target = nominated()
		assertTrue(ledger.adoptToken(target, "id:t2"))
		assertTrue(ledger.reenrolled(target, "id:t3", proofTs = null))
		assertTrue(ledger.acceptResync("relay-a", ts = NOW + 1, fcmToken = "id:t4"))
		assertEquals(RelayKey.ofHex(REFERENCE_PUBLIC), ledger.relayKey())
		assertEquals(candidate, ledger.candidate())
	}

	@Test
	fun `a record is told apart by the keys it lives under`() {
		nominated()
		val (pinned, next, other) = RelayFixtures.boots
		assertEquals(LiveUnder.Pinned, ledger.liveUnder(pinned.keys()))
		assertEquals(LiveUnder.Candidate, ledger.liveUnder(next.keys()))
		assertEquals(LiveUnder.OtherRelayKey, ledger.liveUnder(other.keys()))
		for (boot in RelayFixtures.boots) {
			assertEquals(LiveUnder.OtherVapidKey, ledger.liveUnder(boot.keys(RelayFixtures.OTHER_VAPID)))
		}
		bench.store.values -= "vapid_key"
		for (vapidKey in listOf(RelayFixtures.VAPID, RelayFixtures.OTHER_VAPID)) {
			assertEquals(LiveUnder.Pinned, ledger.liveUnder(pinned.keys(vapidKey)))
			assertEquals(LiveUnder.OtherRelayKey, ledger.liveUnder(next.keys(vapidKey)))
			assertEquals(LiveUnder.OtherRelayKey, ledger.liveUnder(other.keys(vapidKey)))
		}
	}

	@Test
	fun `only another relay key breaks by itself`() {
		assertEquals(listOf(LiveUnder.OtherRelayKey), LiveUnder.entries.filter { it.broken != null })
		assertEquals(RelayBreak.RelayKeyChanged, LiveUnder.OtherRelayKey.broken)
	}
}
