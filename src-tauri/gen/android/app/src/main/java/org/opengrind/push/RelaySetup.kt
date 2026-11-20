package org.opengrind.push

import android.app.Activity
import android.content.Context
import android.os.Handler
import android.os.Looper
import app.tauri.plugin.Invoke
import org.opengrind.push.relay.EndpointDigest
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.UnifiedPush
import org.unifiedpush.android.connector.data.PushEndpoint

object RelaySetup {
	private enum class Phase {
		Choosing,
		Registering,
		Enrolling,
	}

	private const val REGISTER_TIMEOUT_MS = 20_000L
	private const val CHOOSER_GRACE_MS = 500L

	private val handler = Handler(Looper.getMainLooper())

	private var generation = 0L
	private var phase: Phase? = null
	private var instance: String? = null
	private var vapid: String? = null
	private var endpointDigest: String? = null
	private var pendingBegin: Invoke? = null
	private var timeout: Runnable? = null

	@Synchronized
	fun begin(activity: Activity, vapid: String, invoke: Invoke) {
		val context = activity.applicationContext
		cancel(context)
		if (UnifiedPush.getDistributors(context).isEmpty()) {
			return invoke.reject(RelayContract.ERROR_NO_DISTRIBUTOR)
		}
		val chosen = generation
		phase = Phase.Choosing
		this.vapid = vapid
		pendingBegin = invoke
		try {
			UnifiedPush.tryUseCurrentOrDefaultDistributor(activity) { picked ->
				distributorPicked(context, chosen, picked)
			}
		} catch (e: Exception) {
			distributorPicked(context, chosen, false)
		}
	}

	@Synchronized
	fun resumed() {
		if (phase != Phase.Choosing) return
		val waiting = generation
		handler.postDelayed({ chooserAbandoned(waiting) }, CHOOSER_GRACE_MS)
	}

	@Synchronized
	fun cancel(context: Context) {
		generation++
		pendingBegin?.reject(RelayContract.ERROR_CANCELLED)
		abandon(context, instance ?: RelayPairing.setupInstance(context))
		clear()
	}

	@Synchronized
	fun endpointArrived(context: Context, endpoint: PushEndpoint, instance: String): Boolean {
		if (!owns(instance)) return false
		val digest = endpoint.pubKeySet?.let { EndpointDigest.of(endpoint.url, it.pubKey, it.auth) }
		when (phase) {
			Phase.Registering -> if (digest == null) {
				failRegistration(context, RelayContract.ERROR_REGISTRATION_FAILED)
			} else {
				endpointDigest = digest
				phase = Phase.Enrolling
				stopTimeout()
			}
			Phase.Enrolling -> if (digest != endpointDigest) lose(context)
			Phase.Choosing, null -> Unit
		}
		return true
	}

	@Synchronized
	fun messageArrived(instance: String): Boolean = owns(instance)

	@Synchronized
	fun registrationFailed(context: Context, reason: FailedReason, instance: String): Boolean {
		if (!owns(instance)) return false
		if (phase == Phase.Registering) failRegistration(context, markerOf(reason)) else lose(context)
		return true
	}

	@Synchronized
	fun unregistered(context: Context, instance: String): Boolean {
		if (!owns(instance)) return false
		if (phase == Phase.Registering) {
			failRegistration(context, RelayContract.ERROR_DISTRIBUTOR_UNAVAILABLE)
		} else {
			lose(context)
		}
		return true
	}

	@Synchronized
	private fun distributorPicked(context: Context, chosen: Long, picked: Boolean) {
		if (chosen != generation || phase != Phase.Choosing) return
		if (!picked) {
			pendingBegin?.reject(RelayContract.ERROR_DISTRIBUTOR_UNAVAILABLE)
			clear()
			return
		}
		val setupInstance = RelayPairing.nextSetupInstance(context)
		RelayPairing.setSetupInstance(context, setupInstance)
		instance = setupInstance
		phase = Phase.Registering
		try {
			UnifiedPush.register(context, setupInstance, null, vapid)
		} catch (e: Exception) {
			failRegistration(context, RelayContract.ERROR_REGISTRATION_FAILED)
			return
		}
		val expire = Runnable { timedOut(context, chosen) }
		timeout = expire
		handler.postDelayed(expire, REGISTER_TIMEOUT_MS)
	}

	@Synchronized
	private fun chooserAbandoned(waiting: Long) {
		if (waiting != generation || phase != Phase.Choosing) return
		pendingBegin?.reject(RelayContract.ERROR_CANCELLED)
		clear()
	}

	@Synchronized
	private fun timedOut(context: Context, chosen: Long) {
		if (chosen != generation || phase != Phase.Registering) return
		failRegistration(context, RelayContract.ERROR_TIMED_OUT)
	}

	private fun owns(instance: String): Boolean = phase != null && instance == this.instance

	private fun failRegistration(context: Context, marker: String) {
		pendingBegin?.reject(marker)
		abandon(context, instance)
		clear()
	}

	private fun lose(context: Context) {
		pendingBegin?.reject(RelayContract.ERROR_SETUP_LOST)
		abandon(context, instance)
		clear()
	}

	private fun abandon(context: Context, setupInstance: String?) {
		if (setupInstance == null) return
		runCatching { UnifiedPush.unregister(context, setupInstance) }
		RelayPairing.setSetupInstance(context, null)
	}

	private fun stopTimeout() {
		timeout?.let { handler.removeCallbacks(it) }
		timeout = null
	}

	private fun clear() {
		stopTimeout()
		phase = null
		instance = null
		vapid = null
		endpointDigest = null
		pendingBegin = null
	}

	private fun markerOf(reason: FailedReason): String = when (reason) {
		FailedReason.ACTION_REQUIRED -> RelayContract.ERROR_ACTION_REQUIRED
		FailedReason.VAPID_REQUIRED -> RelayContract.ERROR_VAPID_REQUIRED
		FailedReason.NETWORK -> RelayContract.ERROR_NETWORK
		FailedReason.INTERNAL_ERROR -> RelayContract.ERROR_REGISTRATION_FAILED
	}
}
