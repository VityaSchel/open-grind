package org.opengrind.push.relay

import org.opengrind.push.OrphanedTokens
import org.opengrind.push.PreferenceEdit
import org.opengrind.push.PreferenceStore
import org.opengrind.push.RelayBreak
import org.opengrind.push.RelayCommitment
import org.opengrind.push.RelayStop

class RelayLedger(
	private val store: PreferenceStore,
	private val nowSeconds: () -> Long,
	private val lock: Any = Any(),
	private val onTokensDropped: (Int) -> Unit = {},
) {
	fun instance(): String? = synchronized(lock) { store.string(INSTANCE) }

	fun relayKey(): RelayKey? = synchronized(lock) { store.string(RELAY_KEY)?.let(RelayKey::ofHex) }

	fun vapidKey(): String? = synchronized(lock) { store.string(VAPID_KEY) }

	fun candidate(): RelayKey? = synchronized(lock) { store.string(CANDIDATE)?.let(RelayKey::ofHex) }

	fun proofKeys(): Set<RelayKey> = synchronized(lock) { setOfNotNull(relayKey(), candidate()) }

	fun liveUnder(keys: ServerKeys): LiveUnder = synchronized(lock) {
		val vapidKey = vapidKey()
		when {
			vapidKey != null && keys.vapidKey != vapidKey -> LiveUnder.OtherVapidKey
			keys.relayKey == relayKey() -> LiveUnder.Pinned
			vapidKey != null && keys.relayKey == candidate() -> LiveUnder.Candidate
			else -> LiveUnder.OtherRelayKey
		}
	}

	fun vapidKeyDiffers(instance: String, keys: ServerKeys, gone: Boolean): Boolean {
		synchronized(lock) {
			if (store.string(INSTANCE) != instance) return false
			val stored = vapidKey()
			val differs = if (stored == null) gone else stored != keys.vapidKey
			val now = nowSeconds()
			val lasted = now - store.long(VAPID_DIFFERS_SINCE, fallback = Long.MAX_VALUE)
			when {
				!differs -> if (VAPID_DIFFERS_SINCE in store) store.edit { remove(VAPID_DIFFERS_SINCE) }
				lasted < 0 -> store.edit { putLong(VAPID_DIFFERS_SINCE, now) }
				lasted >= VAPID_DIFFERS_SECONDS -> {
					replaceBreak(instance, from = RelayBreak.EndpointChanged, to = RelayBreak.Unregistered)
					markBroken(RelayBreak.Unregistered, instance)
				}
			}
			return differs
		}
	}

	fun paired(): Boolean = synchronized(lock) { instance() != null && relayKey() != null }

	fun broken(): RelayBreak? =
		synchronized(lock) { store.string(BROKEN)?.let { RelayBreak.of(it) ?: RelayBreak.Unregistered } }

	fun profileId(): String? = synchronized(lock) { store.string(PROFILE_ID) }

	fun fcmToken(): String? = synchronized(lock) { store.string(FCM_TOKEN) }

	fun enrollment(): RelayEnrollment? = synchronized(lock) {
		val to = store.string(TO) ?: return@synchronized null
		val p256dh = store.string(P256DH) ?: return@synchronized null
		val auth = store.string(AUTH) ?: return@synchronized null
		RelayEnrollment.of(to, p256dh, auth)
	}

	fun registered(): Set<String> = synchronized(lock) { store.strings(REGISTERED) }

	fun pendingDelete(ofProfile: String? = null): Set<String> =
		synchronized(lock) { if (pairedAs(ofProfile)) store.strings(PENDING_DELETE) else emptySet() }

	fun registrationDue(): Boolean = synchronized(lock) {
		if (PAUSED in store) return@synchronized !retiring() && everyToken().isNotEmpty()
		val token = store.string(FCM_TOKEN) ?: return@synchronized false
		!retiring() && (token !in store.strings(REGISTERED) || store.strings(PENDING_DELETE).isNotEmpty())
	}

	fun everyToken(): Set<String> = synchronized(lock) {
		val deleted = store.string(DELETED_TOKEN)
		val current = store.string(FCM_TOKEN)?.takeIf { it != deleted }
		store.strings(REGISTERED) + store.strings(PENDING_DELETE) + listOfNotNull(current)
	}

	fun setupInstance(): String? = synchronized(lock) { store.string(SETUP_INSTANCE) }

	fun nextSetupInstance(): String =
		synchronized(lock) { if (instance() == FIRST_INSTANCE) SECOND_INSTANCE else FIRST_INSTANCE }

	fun setSetupInstance(instance: String?) {
		synchronized(lock) {
			if (instance == null && SETUP_INSTANCE !in store) return
			store.edit { if (instance == null) remove(SETUP_INSTANCE) else putString(SETUP_INSTANCE, instance) }
		}
	}

	fun commit(commitment: RelayCommitment): String? {
		synchronized(lock) {
			val previous = store.string(INSTANCE)
			val retired = everyToken() - setOfNotNull(commitment.fcmToken)
			store.edit {
				putString(SERVER, commitment.server)
				putString(INSTANCE, commitment.instance)
				putString(RELAY_KEY, commitment.relayKeyHex)
				putString(VAPID_KEY, commitment.vapidKey)
				remove(CANDIDATE)
				remove(VAPID_DIFFERS_SINCE)
				putString(PROFILE_ID, commitment.profileId)
				if (commitment.fcmToken == null) remove(FCM_TOKEN) else putString(FCM_TOKEN, commitment.fcmToken)
				remove(DELETED_TOKEN)
				remove(REGISTERED)
				putStrings(PENDING_DELETE, retired)
				putString(TO, commitment.enrollment.to)
				putString(P256DH, commitment.enrollment.p256dh)
				putString(AUTH, commitment.enrollment.auth)
				removeNextEnrollment()
				putLong(LAST_RESYNC_TS, clampedResyncTs(commitment.resyncTs, nowSeconds()))
				remove(SEEN)
				remove(BROKEN)
				remove(SETUP_INSTANCE)
				remove(UNFINISHED_STOP)
				remove(RETIRING)
				remove(PAUSED)
				remove(REENROLL_SINCE)
				remove(REENROLL_TRIES)
				remove(LAST_CHECK)
				remove(CHECK_PUT_OFF_UNTIL)
			}
			return previous?.takeIf { it != commitment.instance }
		}
	}

	fun markBroken(reason: RelayBreak, instance: String, relayKeyHex: String? = null, ofProfile: String? = null) {
		synchronized(lock) {
			if (store.string(INSTANCE) != instance || BROKEN in store || !pairedAs(ofProfile)) return
			if (relayKeyHex != null && store.string(RELAY_KEY) != relayKeyHex) return
			store.edit { putString(BROKEN, reason.wire) }
		}
	}

	fun replaceBreak(instance: String, from: RelayBreak, to: RelayBreak) {
		synchronized(lock) {
			if (store.string(INSTANCE) != instance || broken() != from) return
			store.edit {
				putString(BROKEN, to.wire)
				removeNextEnrollment()
			}
		}
	}

	fun clearBreak(instance: String, reason: RelayBreak) {
		synchronized(lock) {
			if (store.string(INSTANCE) != instance || broken() != reason) return
			store.edit { remove(BROKEN) }
		}
	}

	fun nextEnrollment(): RelayEnrollment? = synchronized(lock) {
		val to = store.string(NEXT_TO) ?: return@synchronized null
		val p256dh = store.string(NEXT_P256DH) ?: return@synchronized null
		val auth = store.string(NEXT_AUTH) ?: return@synchronized null
		RelayEnrollment.of(to, p256dh, auth)
	}

	fun endpointChanged(instance: String, next: RelayEnrollment?) {
		synchronized(lock) {
			if (store.string(INSTANCE) != instance) return
			val current = broken()
			if (current != null && current != RelayBreak.EndpointChanged) return
			if (current == RelayBreak.EndpointChanged && nextEnrollment() == next) return
			store.edit {
				putString(BROKEN, RelayBreak.EndpointChanged.wire)
				if (next == null) {
					removeNextEnrollment()
				} else {
					putString(NEXT_TO, next.to)
					putString(NEXT_P256DH, next.p256dh)
					putString(NEXT_AUTH, next.auth)
				}
			}
		}
	}

	fun endpointMoved(
		instance: String,
		moved: RelayEnrollment,
		fcmToken: String?,
		repinned: RelayKey? = null,
	): Boolean {
		synchronized(lock) {
			if (store.string(INSTANCE) != instance || broken() != RelayBreak.EndpointChanged) return false
			if (nextEnrollment() != moved) return false
			if (repinned != null && repinned != candidate()) return false
			store.edit {
				enrolledAt(moved)
				if (fcmToken != null) {
					replaceToken(fcmToken)
					if (repinned != null) pin(repinned)
				}
			}
			return true
		}
	}

	fun adoptToken(target: RelayTarget, fcmToken: String, repinned: RelayKey? = null): Boolean = synchronized(lock) {
		val adopted = repinned == null && store.string(FCM_TOKEN) == fcmToken
		!adopted && reenrolled(target, fcmToken, proofTs = null, repinned = repinned)
	}

	fun seen(signatureHex: String): Boolean = synchronized(lock) { signatureHex in seenRing() }

	fun seenBefore(signatureHex: String): Boolean {
		synchronized(lock) {
			val seen = SeenSignatures.remember(seenRing(), signatureHex)
			if (!seen.repeated) store.edit { putString(SEEN, seen.ring.joinToString(SEEN_SEPARATOR)) }
			return seen.repeated
		}
	}

	fun acceptResync(instance: String, ts: Long, fcmToken: String): Boolean {
		synchronized(lock) {
			if (store.string(INSTANCE) != instance) return false
			val now = nowSeconds()
			if (ts <= clampedResyncTs(store.long(LAST_RESYNC_TS, fallback = 0L), now)) return false
			store.edit {
				replaceToken(fcmToken)
				putLong(LAST_RESYNC_TS, clampedResyncTs(ts, now))
			}
			return true
		}
	}

	fun registrationStarting(token: String) {
		synchronized(lock) {
			if (store.string(DELETED_TOKEN) != token) return
			store.edit { remove(DELETED_TOKEN) }
		}
	}

	fun recordRegistered(token: String, ofProfile: String? = null) {
		synchronized(lock) {
			if (!pairedAs(ofProfile)) return
			val key = if (store.string(FCM_TOKEN) == token) REGISTERED else PENDING_DELETE
			store.edit {
				putStrings(key, store.strings(key) + token)
				withoutOrphan(token)
			}
		}
	}

	fun recordDeleted(token: String, ofProfile: String? = null) {
		synchronized(lock) {
			if (!pairedAs(ofProfile)) return
			store.edit {
				putStrings(REGISTERED, store.strings(REGISTERED) - token)
				putStrings(PENDING_DELETE, store.strings(PENDING_DELETE) - token)
				if (store.string(FCM_TOKEN) == token) putString(DELETED_TOKEN, token)
			}
		}
	}

	fun forget(stop: RelayStop? = null): Boolean {
		synchronized(lock) {
			val pairingKeys = store.keys - KEPT_KEYS
			if (pairingKeys.isEmpty()) return orphansPending()
			val profileId = store.string(PROFILE_ID)
			val undeleted = everyToken()
			val stopped = stop ?: unfinishedStop()
			val enrolled = enrollment()?.record?.takeIf { stopped == null }
			if (profileId != null && undeleted.isNotEmpty() && profileId != store.string(ORPHANED_PROFILE)) dropOrphans()
			store.edit {
				pairingKeys.forEach { key -> remove(key) }
				if (stopped != null) putString(STOP, stopped.wire)
				if (profileId != null && undeleted.isNotEmpty()) {
					putString(ORPHANED_PROFILE, profileId)
					putStrings(ORPHANED_TOKENS, store.strings(ORPHANED_TOKENS) + undeleted)
				}
				if (enrolled != null) putStrings(ORPHANED_RECORDS, store.strings(ORPHANED_RECORDS) + entryOf(enrolled))
			}
			return orphansPending()
		}
	}

	fun retire() {
		synchronized(lock) {
			if (INSTANCE !in store) return
			store.edit { putBoolean(RETIRING, true) }
		}
	}

	fun unretire() {
		synchronized(lock) {
			if (RETIRING !in store) return
			store.edit { remove(RETIRING) }
		}
	}

	fun retiring(): Boolean = synchronized(lock) { store.boolean(RETIRING, fallback = false) }

	fun pause() {
		synchronized(lock) {
			if (INSTANCE !in store || PAUSED in store) return
			store.edit { putBoolean(PAUSED, true) }
		}
	}

	fun resume() {
		synchronized(lock) {
			if (PAUSED !in store) return
			store.edit { remove(PAUSED) }
		}
	}

	fun paused(): Boolean = synchronized(lock) { PAUSED in store }

	fun target(): RelayTarget? = synchronized(lock) {
		RelayTarget(
			instance = instance() ?: return@synchronized null,
			profileId = profileId() ?: return@synchronized null,
			relayKey = relayKey() ?: return@synchronized null,
			enrollment = enrollment() ?: return@synchronized null,
		).takeIf(::serves)
	}

	fun serves(target: RelayTarget): Boolean = synchronized(lock) {
		owns(target) && BROKEN !in store && RETIRING !in store && UNFINISHED_STOP !in store
	}

	fun nominate(target: RelayTarget, candidate: RelayKey): Boolean {
		synchronized(lock) {
			if (!serves(target)) return false
			if (candidate() != candidate) store.edit { putString(CANDIDATE, candidate.hex) }
			return true
		}
	}

	fun dropCandidate(target: RelayTarget, unless: RelayKey) {
		synchronized(lock) {
			if (!serves(target) || CANDIDATE !in store || candidate() == unless) return
			store.edit { remove(CANDIDATE) }
		}
	}

	fun reenrolled(target: RelayTarget, fcmToken: String, proofTs: Long?, repinned: RelayKey? = null): Boolean {
		synchronized(lock) {
			if (!serves(target)) return false
			if (repinned != null && repinned != candidate()) return false
			store.edit {
				replaceToken(fcmToken)
				if (repinned != null) pin(repinned)
				if (proofTs != null) {
					val last = store.long(LAST_RESYNC_TS, fallback = 0L)
					putLong(LAST_RESYNC_TS, maxOf(last, clampedResyncTs(proofTs, nowSeconds())))
				}
			}
			return true
		}
	}

	fun abandon(target: RelayTarget) {
		synchronized(lock) {
			if (enrollment()?.record == target.enrollment.record || STOP in store || UNFINISHED_STOP in store) return
			queueUnenroll(target.enrollment.record)
		}
	}

	fun adoptEndpoint(instance: String, next: RelayEnrollment): Boolean {
		synchronized(lock) {
			if (store.string(INSTANCE) != instance || broken() != RelayBreak.EndpointChanged) return false
			if (nextEnrollment() != next) return false
			store.edit { enrolledAt(next) }
			return true
		}
	}

	fun reenrollRun(): ReenrollRun? = synchronized(lock) {
		if (REENROLL_SINCE !in store) return@synchronized null
		ReenrollRun(
			number = store.long(REENROLL_NUMBER, 0L),
			since = store.long(REENROLL_SINCE, 0L),
			tries = store.long(REENROLL_TRIES, 0L),
		)
	}

	fun beginReenroll() {
		synchronized(lock) {
			if (INSTANCE !in store) return
			store.edit {
				putLong(REENROLL_NUMBER, store.long(REENROLL_NUMBER, 0L) + 1)
				putLong(REENROLL_SINCE, nowSeconds())
				putLong(REENROLL_TRIES, 0L)
			}
		}
	}

	fun reenrollTried(run: ReenrollRun) {
		synchronized(lock) {
			if (reenrollRun()?.number != run.number) return
			store.edit { putLong(REENROLL_TRIES, run.tries + 1) }
		}
	}

	fun endReenroll(run: ReenrollRun): Boolean {
		synchronized(lock) {
			if (reenrollRun()?.number != run.number) return false
			store.edit {
				remove(REENROLL_SINCE)
				remove(REENROLL_TRIES)
			}
			return true
		}
	}

	fun checkDue(intervalSeconds: Long): Boolean = synchronized(lock) {
		val sinceSeconds = nowSeconds() - store.long(LAST_CHECK, fallback = 0L)
		sinceSeconds < 0 || sinceSeconds >= intervalSeconds
	}

	fun putOffCheck(seconds: Long) {
		synchronized(lock) {
			if (INSTANCE !in store) return
			store.edit { putLong(CHECK_PUT_OFF_UNTIL, nowSeconds() + minOf(seconds, MAX_PUT_OFF_SECONDS)) }
		}
	}

	fun checkPutOff(): Boolean =
		synchronized(lock) { store.long(CHECK_PUT_OFF_UNTIL, fallback = 0L) - nowSeconds() in 1..MAX_PUT_OFF_SECONDS }

	fun recordChecked() {
		synchronized(lock) {
			if (INSTANCE !in store) return
			store.edit {
				putLong(LAST_CHECK, nowSeconds())
				remove(CHECK_PUT_OFF_UNTIL)
			}
		}
	}

	fun beginStop(stop: RelayStop) = synchronized(lock) { store.edit { putString(UNFINISHED_STOP, stop.wire) } }

	fun beginStopOnServerChange(server: String): Boolean {
		synchronized(lock) {
			if (INSTANCE !in store || UNFINISHED_STOP in store) return false
			val pairedWith = store.string(SERVER) ?: LEGACY_SERVER
			if (pairedWith.trimEnd('/') == server.trimEnd('/')) return false
			store.edit {
				putString(UNFINISHED_STOP, RelayStop.ServerChanged.wire)
				remove(ORPHANED_RECORDS)
			}
			return true
		}
	}

	fun unfinishedStop(): RelayStop? = synchronized(lock) { store.string(UNFINISHED_STOP)?.let(::stopOf) }

	fun endStop() = synchronized(lock) { store.edit { remove(UNFINISHED_STOP) } }

	fun takeStop(): RelayStop? {
		synchronized(lock) {
			if (STOP !in store) return null
			val stop = stopOf(store.string(STOP))
			store.edit { remove(STOP) }
			return stop
		}
	}

	fun orphansPending(): Boolean = synchronized(lock) { ORPHANED_TOKENS in store || ORPHANED_RECORDS in store }

	fun queueUnenroll(record: RelayRecord) {
		synchronized(lock) {
			val queued = store.strings(ORPHANED_RECORDS)
			if (entryOf(record) in queued) return
			store.edit { putStrings(ORPHANED_RECORDS, queued + entryOf(record)) }
		}
	}

	fun orphanedRecords(): Set<RelayRecord> =
		synchronized(lock) { store.strings(ORPHANED_RECORDS).mapNotNull(::recordOf).toSet() }

	fun recordUnenrolled(record: RelayRecord) {
		synchronized(lock) {
			val queued = store.strings(ORPHANED_RECORDS)
			if (entryOf(record) !in queued) return
			val left = queued - entryOf(record)
			store.edit { if (left.isEmpty()) remove(ORPHANED_RECORDS) else putStrings(ORPHANED_RECORDS, left) }
		}
	}

	fun orphans(): OrphanedTokens? {
		synchronized(lock) {
			val profileId = store.string(ORPHANED_PROFILE) ?: return null
			val tokens = store.strings(ORPHANED_TOKENS).takeIf { it.isNotEmpty() } ?: return null
			return OrphanedTokens(profileId, tokens)
		}
	}

	fun orphaned(token: String, profileId: String): Boolean = synchronized(lock) {
		store.string(ORPHANED_PROFILE) == profileId && token in store.strings(ORPHANED_TOKENS)
	}

	fun orphanDeleted(token: String, profileId: String) {
		synchronized(lock) {
			if (!orphaned(token, profileId)) return
			store.edit { withoutOrphan(token) }
		}
	}

	fun dropOrphans(ofProfile: String? = null) {
		synchronized(lock) {
			if (ORPHAN_KEYS.none { it in store }) return
			if (ofProfile != null && store.string(ORPHANED_PROFILE) != ofProfile) return
			val dropped = store.strings(ORPHANED_TOKENS).size
			store.edit {
				remove(ORPHANED_TOKENS)
				remove(ORPHANED_PROFILE)
			}
			if (dropped > 0) onTokensDropped(dropped)
		}
	}

	private fun seenRing(): List<String> =
		store.string(SEEN)?.split(SEEN_SEPARATOR)?.filter(String::isNotEmpty).orEmpty()

	private fun pairedAs(ofProfile: String?): Boolean =
		INSTANCE in store && (ofProfile == null || store.string(PROFILE_ID) == ofProfile)

	private fun PreferenceEdit.withoutOrphan(token: String) {
		val orphans = store.strings(ORPHANED_TOKENS)
		if (token !in orphans) return
		val left = orphans - token
		if (left.isEmpty()) {
			remove(ORPHANED_TOKENS)
			remove(ORPHANED_PROFILE)
		} else {
			putStrings(ORPHANED_TOKENS, left)
		}
	}

	private fun PreferenceEdit.replaceToken(fcmToken: String) {
		val replaced = store.string(FCM_TOKEN)
		if (replaced == fcmToken) return
		val undeleted = replaced?.takeIf { it != store.string(DELETED_TOKEN) }
		putString(FCM_TOKEN, fcmToken)
		remove(DELETED_TOKEN)
		putStrings(REGISTERED, store.strings(REGISTERED) - setOfNotNull(replaced))
		putStrings(PENDING_DELETE, store.strings(PENDING_DELETE) + setOfNotNull(undeleted) - fcmToken)
	}

	private fun PreferenceEdit.pin(candidate: RelayKey) {
		putString(RELAY_KEY, candidate.hex)
		remove(CANDIDATE)
	}

	private fun owns(target: RelayTarget): Boolean =
		store.string(INSTANCE) == target.instance &&
			store.string(PROFILE_ID) == target.profileId &&
			relayKey() == target.relayKey &&
			enrollment() == target.enrollment

	private fun PreferenceEdit.enrolledAt(endpoint: RelayEnrollment) {
		putString(TO, endpoint.to)
		putString(P256DH, endpoint.p256dh)
		putString(AUTH, endpoint.auth)
		removeNextEnrollment()
		remove(BROKEN)
	}

	private fun PreferenceEdit.removeNextEnrollment() {
		remove(NEXT_TO)
		remove(NEXT_P256DH)
		remove(NEXT_AUTH)
	}

	private fun stopOf(wire: String?): RelayStop = RelayStop.of(wire) ?: RelayStop.Unverified

	private fun entryOf(record: RelayRecord): String = "${record.p256dh}$RECORD_SEPARATOR${record.auth}"

	private fun recordOf(entry: String): RelayRecord? {
		val (p256dh, auth) = entry.split(RECORD_SEPARATOR).takeIf { it.size == 2 } ?: return null
		return RelayRecord(p256dh, auth)
	}

	private companion object {
		const val SERVER = "server"
		const val LEGACY_SERVER = "https://push.opengrind.org"
		const val INSTANCE = "instance"
		const val RELAY_KEY = "relay_key"
		const val VAPID_KEY = "vapid_key"
		const val VAPID_DIFFERS_SINCE = "vapid_differs_since"
		const val VAPID_DIFFERS_SECONDS = 24 * 60 * 60L
		const val CANDIDATE = "candidate_relay_key"
		const val PROFILE_ID = "profile_id"
		const val FCM_TOKEN = "fcm_token"
		const val DELETED_TOKEN = "deleted_token"
		const val REGISTERED = "registered"
		const val PENDING_DELETE = "pending_delete"
		const val TO = "to"
		const val P256DH = "p256dh"
		const val AUTH = "auth"
		const val NEXT_TO = "next_to"
		const val NEXT_P256DH = "next_p256dh"
		const val NEXT_AUTH = "next_auth"
		const val LAST_RESYNC_TS = "last_resync_ts"
		const val LAST_CHECK = "last_check"
		const val CHECK_PUT_OFF_UNTIL = "check_put_off_until"
		const val MAX_PUT_OFF_SECONDS = 10 * 60L
		const val STOP = "stop"
		const val UNFINISHED_STOP = "unfinished_stop"
		const val RETIRING = "retiring"
		const val PAUSED = "paused"
		const val REENROLL_NUMBER = "reenroll_number"
		const val REENROLL_SINCE = "reenroll_since"
		const val REENROLL_TRIES = "reenroll_tries"
		const val SEEN = "seen"
		const val BROKEN = "broken"
		const val SETUP_INSTANCE = "setup_instance"
		const val ORPHANED_TOKENS = "orphaned_tokens"
		const val ORPHANED_PROFILE = "orphaned_profile"
		const val ORPHANED_RECORDS = "orphaned_records"
		val ORPHAN_KEYS = setOf(ORPHANED_TOKENS, ORPHANED_PROFILE)
		val KEPT_KEYS = ORPHAN_KEYS + ORPHANED_RECORDS + STOP + UNFINISHED_STOP
		const val SEEN_SEPARATOR = ","
		const val RECORD_SEPARATOR = ":"
		const val FIRST_INSTANCE = "relay-a"
		const val SECOND_INSTANCE = "relay-b"
	}
}
