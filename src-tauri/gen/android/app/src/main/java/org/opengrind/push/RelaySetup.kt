package org.opengrind.push

import android.app.Activity
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import app.tauri.plugin.Invoke
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import org.opengrind.push.relay.Enrolled
import org.opengrind.push.relay.EnrollmentWaits
import org.opengrind.push.relay.RelayEnroller
import org.opengrind.push.relay.RelayEnrollment
import org.opengrind.push.relay.RelayKey
import org.opengrind.push.relay.RelayProof
import org.opengrind.push.relay.ServerKeys
import org.opengrind.push.relay.ServerOutcome
import org.opengrind.push.relay.SignedEnvelope
import org.opengrind.push.relay.leavesRecord
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.UnifiedPush
import org.unifiedpush.android.connector.data.PushEndpoint

object RelaySetup {
	private const val ENDPOINT_TIMEOUT_MS = 20_000L
	private const val CHOOSER_GRACE_MS = 500L

	private val handler = Handler(Looper.getMainLooper())
	private val worker = Executors.newSingleThreadExecutor { task -> Thread(task, "opengrind-relay-setup") }

	private var attempt: Attempt? = null

	@Synchronized
	fun begin(activity: Activity, profileId: String, invoke: Invoke) {
		val context = activity.applicationContext
		cancel(context)
		if (UnifiedPush.getDistributors(context).isEmpty()) {
			return invoke.reject(RelayContract.ERROR_NO_DISTRIBUTOR)
		}
		val started = Attempt(profileId, invoke)
		attempt = started
		worker.execute { finish(context, started, failureOf { setUp(activity, context, started) }) }
	}

	@Synchronized
	fun resumed() {
		val choosing = attempt?.takeIf { it.choosing } ?: return
		handler.postDelayed({ choosing.chooserAbandoned() }, CHOOSER_GRACE_MS)
	}

	@Synchronized
	fun cancel(context: Context) {
		val cancelled = attempt
		attempt = null
		cancelled?.end(RelayContract.ERROR_CANCELLED)
		abandon(context, cancelled?.instance ?: RelayPairing.setupInstance(context))
	}

	@Synchronized
	fun endpointArrived(context: Context, endpoint: PushEndpoint, instance: String): Boolean {
		val owner = owner(instance) ?: return false
		val arrived = endpoint.pubKeySet?.let { RelayEnrollment.of(endpoint.url, it.pubKey, it.auth) }
		if (!owner.endpointArrived(arrived)) lose(context, owner)
		return true
	}

	@Synchronized
	fun messageArrived(instance: String, content: ByteArray): Boolean {
		val owner = owner(instance) ?: return false
		owner.messageArrived(content)
		return true
	}

	@Synchronized
	fun registrationFailed(context: Context, reason: FailedReason, instance: String): Boolean {
		val owner = owner(instance) ?: return false
		if (!owner.endpointFailed(markerOf(reason))) lose(context, owner)
		return true
	}

	@Synchronized
	fun unregistered(context: Context, instance: String): Boolean {
		val owner = owner(instance) ?: return false
		if (!owner.endpointFailed(RelayContract.ERROR_DISTRIBUTOR_UNAVAILABLE)) lose(context, owner)
		return true
	}

	private fun setUp(activity: Activity, context: Context, attempt: Attempt): String? {
		val reply = PushServer.keys()
		val keys = reply.keys?.takeIf { reply.outcome == ServerOutcome.Done } ?: return markerOf(reply.outcome)
		attempt.relayKey = keys.relayKey
		when (attempt.chooseDistributor(activity)) {
			Choice.Picked -> Unit
			Choice.Declined -> return RelayContract.ERROR_DISTRIBUTOR_UNAVAILABLE
			Choice.Abandoned, null -> return RelayContract.ERROR_CANCELLED
		}
		val instance = register(context, attempt, keys) ?: return RelayContract.ERROR_CANCELLED
		val enrollment = when (val endpoint = attempt.endpoint(ENDPOINT_TIMEOUT_MS)) {
			is Endpoint.Arrived -> endpoint.enrollment
			is Endpoint.Failed -> return endpoint.marker
			null -> return if (attempt.cancelled) RelayContract.ERROR_CANCELLED else RelayContract.ERROR_TIMED_OUT
		}
		val enrolled = RelayEnroller(PushServer, attempt).enroll(enrollment)
		if (enrolled.leavesRecord) RelayPairing.queueUnenroll(context, enrollment.record)
		return when (enrolled) {
			is Enrolled.Ready -> committed(context, attempt, instance, keys, enrollment, enrolled)
			is Enrolled.Failed -> markerOf(enrolled.outcome)
			Enrolled.ProofMissing -> RelayContract.ERROR_TIMED_OUT
			is Enrolled.Cancelled -> RelayContract.ERROR_CANCELLED
		}
	}

	@Synchronized
	private fun register(context: Context, attempt: Attempt, keys: ServerKeys): String? {
		if (attempt !== this.attempt) return null
		val instance = RelayPairing.nextSetupInstance(context)
		RelayPairing.setSetupInstance(context, instance)
		attempt.instance = instance
		UnifiedPush.register(context, instance, null, keys.vapidKey)
		return instance
	}

	@Synchronized
	private fun committed(
		context: Context,
		attempt: Attempt,
		instance: String,
		keys: ServerKeys,
		enrollment: RelayEnrollment,
		ready: Enrolled.Ready,
	): String? {
		if (attempt !== this.attempt) {
			RelayPairing.queueUnenroll(context, enrollment.record)
			return RelayContract.ERROR_CANCELLED
		}
		RelayJobService.cancel(context)
		val replaced = RelayPairing.commit(
			context,
			RelayCommitment(
				instance = instance,
				relayKeyHex = keys.relayKey.hex,
				profileId = attempt.profileId,
				fcmToken = ready.fcmToken,
				enrollment = enrollment,
				resyncTs = ready.proofTs,
			),
		)
		replaced?.let { runCatching { UnifiedPush.unregister(context, it) } }
		attempt.instance = null
		return null
	}

	@Synchronized
	private fun finish(context: Context, finished: Attempt, failure: String?) {
		if (failure == null) {
			finished.end(null)
		} else {
			finished.end(failure)
			if (attempt === finished) abandon(context, finished.instance)
		}
		if (attempt === finished) attempt = null
		if (RelayPairing.orphansPending(context)) RelayJobService.scheduleOrphanCleanup(context)
	}

	private fun failureOf(setUp: () -> String?): String? = try {
		setUp()
	} catch (e: Exception) {
		RelayContract.ERROR_REGISTRATION_FAILED
	}

	private fun owner(instance: String): Attempt? = attempt?.takeIf { it.instance == instance }

	private fun lose(context: Context, owner: Attempt) {
		attempt = null
		owner.end(RelayContract.ERROR_SETUP_LOST)
		abandon(context, owner.instance)
	}

	private fun abandon(context: Context, setupInstance: String?) {
		if (setupInstance == null) return
		runCatching { UnifiedPush.unregister(context, setupInstance) }
		RelayPairing.setSetupInstance(context, null)
	}

	private fun markerOf(reason: FailedReason): String = when (reason) {
		FailedReason.ACTION_REQUIRED -> RelayContract.ERROR_ACTION_REQUIRED
		FailedReason.VAPID_REQUIRED -> RelayContract.ERROR_VAPID_REQUIRED
		FailedReason.NETWORK -> RelayContract.ERROR_NETWORK
		FailedReason.INTERNAL_ERROR -> RelayContract.ERROR_REGISTRATION_FAILED
	}

	private fun markerOf(outcome: ServerOutcome): String = when (outcome) {
		is ServerOutcome.Retry -> RelayContract.ERROR_SERVER_UNAVAILABLE
		ServerOutcome.Unverified -> RelayContract.ERROR_SERVER_UNVERIFIED
		ServerOutcome.DestinationRejected -> RelayContract.ERROR_DESTINATION_REJECTED
		ServerOutcome.DestinationFull -> RelayContract.ERROR_DESTINATION_FULL
		ServerOutcome.Exists -> RelayContract.ERROR_ENROLLMENT_EXISTS
		ServerOutcome.Done,
		ServerOutcome.Gone,
		ServerOutcome.CredentialRejected,
		ServerOutcome.Refused,
		ServerOutcome.KeysChanged,
		-> RelayContract.ERROR_SERVER_REFUSED
	}

	private enum class Choice {
		Picked,
		Declined,
		Abandoned,
	}

	private sealed interface Endpoint {
		class Arrived(val enrollment: RelayEnrollment) : Endpoint

		class Failed(val marker: String) : Endpoint
	}

	private class Attempt(val profileId: String, private val invoke: Invoke) : EnrollmentWaits {
		private val lock = Object()
		private val settled = AtomicBoolean(false)

		@Volatile
		var instance: String? = null

		@Volatile
		var relayKey: RelayKey? = null

		@Volatile
		override var cancelled = false
			private set

		@Volatile
		var choosing = false
			private set

		private var choice: Choice? = null
		private var endpoint: Endpoint? = null
		private var proof: RelayProof? = null

		fun end(failure: String?) {
			synchronized(lock) {
				if (failure != null) cancelled = true
				lock.notifyAll()
			}
			if (!settled.compareAndSet(false, true)) return
			if (failure == null) invoke.resolve() else invoke.reject(failure)
		}

		fun chooseDistributor(activity: Activity): Choice? {
			choosing = true
			handler.post {
				try {
					UnifiedPush.tryUseCurrentOrDefaultDistributor(activity) { picked ->
						offer { choice = if (picked) Choice.Picked else Choice.Declined }
					}
				} catch (e: Exception) {
					offer { choice = Choice.Declined }
				}
			}
			val chosen = await(Long.MAX_VALUE) { choice }
			choosing = false
			return chosen
		}

		fun chooserAbandoned() = offer { if (choice == null) choice = Choice.Abandoned }

		fun endpointArrived(arrived: RelayEnrollment?): Boolean = synchronized(lock) {
			when (val current = endpoint) {
				null -> offer {
					endpoint = arrived?.let(Endpoint::Arrived) ?: Endpoint.Failed(RelayContract.ERROR_REGISTRATION_FAILED)
				}
				is Endpoint.Arrived -> return current.enrollment == arrived
				is Endpoint.Failed -> return false
			}
			true
		}

		fun endpointFailed(marker: String): Boolean = synchronized(lock) {
			if (endpoint != null) return false
			offer { endpoint = Endpoint.Failed(marker) }
			true
		}

		fun endpoint(timeoutMs: Long): Endpoint? = await(timeoutMs) { endpoint }

		fun messageArrived(content: ByteArray) {
			val key = relayKey ?: return
			val envelope = SignedEnvelope.split(content) ?: return
			val message = envelope.message() as? RelayProof ?: return
			if (envelope.verifiedBy(key)) offer { proof = message }
		}

		override fun nowMs(): Long = SystemClock.elapsedRealtime()

		override fun pause(ms: Long): Boolean {
			await(ms) { null }
			return !cancelled
		}

		override fun proof(timeoutMs: Long): RelayProof? = await(timeoutMs) { proof }

		private fun offer(change: () -> Unit) = synchronized(lock) {
			change()
			lock.notifyAll()
		}

		private fun <T> await(timeoutMs: Long, read: () -> T?): T? {
			val deadline = if (timeoutMs == Long.MAX_VALUE) Long.MAX_VALUE else nowMs() + timeoutMs
			synchronized(lock) {
				while (true) {
					if (cancelled) return null
					read()?.let { return it }
					val left = deadline - nowMs()
					if (left <= 0) return null
					lock.wait(left)
				}
			}
		}
	}
}
