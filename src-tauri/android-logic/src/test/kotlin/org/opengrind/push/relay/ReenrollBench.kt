package org.opengrind.push.relay

import org.opengrind.push.MemoryPreferences
import org.opengrind.push.PreferenceEdit
import org.opengrind.push.PreferenceStore
import org.opengrind.push.RelayCommitment
import org.opengrind.push.relay.FakeServer.Companion.failed
import org.opengrind.push.relay.FakeServer.Companion.ready
import org.opengrind.push.relay.PairingBench.Companion.NOW
import org.opengrind.push.relay.PairingBench.Companion.PROFILE

internal class Killed : Error()

internal class MemoryServer : PushServerCalls {
	val records = mutableMapOf<RelayRecord, String>()
	val calls = mutableListOf<String>()
	val sentAfterCutoff = mutableListOf<String>()
	var cutOff = false
	var inFlight = 0
	var answer: (call: String) -> ServerReply? = { null }
	var onCall: (call: String) -> Unit = {}
	private val proofs = mutableSetOf<RelayRecord>()
	private var moving: Pair<RelayRecord, RelayRecord>? = null
	private var issued = 0

	fun restart() {
		records.clear()
		proofs.clear()
		moving = null
	}

	private fun called(name: String, reply: () -> ServerReply): ServerReply {
		if (cutOff) sentAfterCutoff += name
		calls += name
		onCall(name)
		return answer(name) ?: reply()
	}

	override fun keys() = called("keys") { failed(ServerOutcome.Refused) }

	override fun check(pinned: RelayKey) = called("check") { ServerReply(ServerOutcome.Done) }

	override fun enroll(enrollment: RelayEnrollment) = called("enroll") {
		if (enrollment.record in records) return@called failed(ServerOutcome.Exists)
		proofs += enrollment.record
		ServerReply(ServerOutcome.Done)
	}

	override fun confirm(enrollment: RelayEnrollment, code: String) = called("confirm") {
		val moved = moving?.takeIf { it.second == enrollment.record }
		if (moved != null) {
			val token = records.remove(moved.first) ?: return@called failed(ServerOutcome.Gone)
			records[moved.second] = token
			return@called ready(token)
		}
		if (!proofs.remove(enrollment.record)) return@called failed(ServerOutcome.Gone)
		issued += 1
		val token = "id:new$issued"
		records[enrollment.record] = token
		ready(token)
	}

	override fun lookup(record: RelayRecord) = called("lookup") {
		records[record]?.let { ready(it) } ?: failed(ServerOutcome.Gone)
	}

	override fun update(current: RelayEnrollment, next: RelayEnrollment) = called("update") {
		if (current.record !in records) return@called failed(ServerOutcome.Gone)
		moving = current.record to next.record
		ServerReply(ServerOutcome.Done)
	}

	override fun unenroll(record: RelayRecord) = called("unenroll") {
		if (records.remove(record) == null) failed(ServerOutcome.Gone) else ServerReply(ServerOutcome.Done)
	}
}

internal class LiveGrindr(private val inUse: () -> Set<String>) : RelayTokenRegistry {
	val live = mutableMapOf<String, String>()
	val calls = mutableListOf<String>()
	val deletedInUse = mutableListOf<String>()
	var signedInAs: String? = PROFILE

	override fun register(token: String, profileId: String): RelayAnswer {
		calls += "register $token"
		if (signedInAs != profileId) return RelayAnswer.AccountChanged
		live[token] = profileId
		return RelayAnswer.Accepted
	}

	override fun unregister(token: String, profileId: String): RelayAnswer {
		calls += "unregister $token"
		if (signedInAs != profileId) return RelayAnswer.AccountChanged
		if (token in inUse()) deletedInUse += token
		live.remove(token)
		return RelayAnswer.Accepted
	}
}

internal class ReenrollDevice {
	val pairing = MemoryPreferences()
	val alarms = MemoryPreferences()
	val server = MemoryServer()
	var now = NOW
	var setupInProgress = false
	var scheduledMs: Long? = null
	var registerJob = false
	var tearingDown = false
	val grindr: LiveGrindr = LiveGrindr { if (tearingDown) emptySet() else inUse() }
	val worker = ArrayDeque<() -> Unit>()

	init {
		val ledger = RelayLedger(pairing, nowSeconds = { now })
		ledger.commit(commitment(OLD, RelayFixtures.enrollment()))
		ledger.recordRegistered(OLD)
		grindr.live[OLD] = PROFILE
	}

	private fun inUse(): Set<String> {
		val ledger = RelayLedger(pairing, nowSeconds = { now })
		return setOfNotNull(ledger.fcmToken(), ledger.enrollment()?.let { server.records[it.record] })
	}

	fun commitment(
		token: String,
		enrollment: RelayEnrollment,
		instance: String = "relay-a",
		profileId: String = PROFILE,
		relayKeyHex: String = RelayFixtures.REFERENCE_PUBLIC,
		vapidKey: String = RelayFixtures.VAPID,
	) = RelayCommitment(
		instance = instance,
		relayKeyHex = relayKeyHex,
		vapidKey = vapidKey,
		profileId = profileId,
		fcmToken = token,
		enrollment = enrollment,
		resyncTs = now,
	)

	fun drain() {
		while (worker.isNotEmpty()) worker.removeFirst()()
	}

	companion object {
		const val OLD = "id:old"
	}
}

private const val HOUR = 3_600L

internal class ReenrollProcess(
	private val device: ReenrollDevice,
	private val killBefore: Int? = null,
	private val fails: (effect: String) -> Boolean = { false },
) {
	val unfinished = mutableListOf<Exception>()
	var steps = 0
		private set
	var onStep: (step: Int, sending: Boolean) -> Unit = { _, _ -> }

	val waits = FakeWaits()
	val setupWaits = FakeWaits()
	val ledger = RelayLedger(Killable(device.pairing), nowSeconds = { device.now })
	val alarms = RelayAlarmLog(Killable(device.alarms))
	val registrar = RelayRegistrar(ledger, SteppedGrindr(), settled = { killSwitch.settled() })
	val plan = ReenrollPlan(ledger, nowSeconds = { device.now }, random = { 0.5 })
	val killSwitch: RelayKillSwitch =
		RelayKillSwitch(ledger, Shutdown(), alarms, nowSeconds = { device.now }, onUnfinished = { unfinished += it })
	val server: PushServerCalls = StopGate(SteppedServer(), killSwitch)
	val reenroller = RelayReenroller(
		ledger = ledger,
		alarms = alarms,
		server = server,
		waits = waits,
		setupInProgress = { device.setupInProgress },
		settled = killSwitch::settled,
	)
	val flow = ReenrollFlow(ledger, plan, Steps(), reenroller::attempt)
	val wake = ReenrollWake(ledger, alarms, flow, nowSeconds = { device.now })
	val maintenance = RelayMaintenance(ledger, server, alarms, settled = killSwitch::settled)

	fun hourlyCheck() {
		device.now += HOUR
		check(force = true)
	}

	fun appOpens() {
		if (ledger.checkPutOff()) return
		check(force = false)
	}

	private fun check(force: Boolean) {
		val upkeep = maintenance.check(force)
		if (killSwitch.fireOn(upkeep)) return
		if (upkeep == Upkeep.Gone) flow.recordGone()
		device.drain()
		if (ledger.registrationDue()) device.worker += { registrar.register() }
		device.drain()
	}

	fun jobRuns() {
		if (device.scheduledMs == null) return
		device.now += device.scheduledMs!! / 1_000
		device.scheduledMs = null
		flow.tryNow()
		device.drain()
	}

	private fun count() {
		steps++
		if (steps == killBefore) throw Killed()
	}

	private fun step(sending: Boolean = false) {
		count()
		onStep(steps, sending)
	}

	private inner class Killable(private val store: PreferenceStore) : PreferenceStore by store {
		override fun edit(changes: PreferenceEdit.() -> Unit) {
			count()
			store.edit(changes)
		}
	}

	private inner class SteppedGrindr : RelayTokenRegistry {
		override fun register(token: String, profileId: String): RelayAnswer {
			count()
			return device.grindr.register(token, profileId)
		}

		override fun unregister(token: String, profileId: String): RelayAnswer {
			count()
			return device.grindr.unregister(token, profileId)
		}
	}

	private inner class SteppedServer : PushServerCalls {
		private fun <T> stepped(call: () -> T): T {
			step(sending = true)
			return call()
		}

		override fun keys() = stepped { device.server.keys() }

		override fun check(pinned: RelayKey) = stepped { device.server.check(pinned) }

		override fun enroll(enrollment: RelayEnrollment) = stepped { device.server.enroll(enrollment) }

		override fun confirm(enrollment: RelayEnrollment, code: String) =
			stepped { device.server.confirm(enrollment, code) }

		override fun lookup(record: RelayRecord) = stepped { device.server.lookup(record) }

		override fun update(current: RelayEnrollment, next: RelayEnrollment) =
			stepped { device.server.update(current, next) }

		override fun unenroll(record: RelayRecord) = stepped { device.server.unenroll(record) }
	}

	private inner class Steps : ReenrollSteps {
		override fun schedule(delayMs: Long) {
			step()
			device.scheduledMs = delayMs
		}

		override fun cancel() {
			step()
			device.scheduledMs = null
		}

		override fun register() {
			step()
			device.worker += { registrar.register() }
		}

		override fun cleanUpOrphans() = step()

		override fun stop(upkeep: Upkeep) {
			killSwitch.fireOn(upkeep)
		}
	}

	private inner class Shutdown : RelayShutdown {
		private fun effect(name: String) {
			step()
			if (fails(name)) throw IllegalStateException(name)
		}

		override fun abortSetup() {
			effect("abort setup")
			setupWaits.cancelled = true
		}

		override fun cancelJobs() {
			effect("cancel jobs")
			device.scheduledMs = null
			waits.cancelled = true
		}

		override fun unregisterDistributor(instance: String) = effect("unregister distributor")

		override fun scheduleOrphanCleanup() = effect("schedule orphan cleanup")

		override fun leaveRelay() = effect("leave relay")

		override fun deleteOrphansPromptly() {
			effect("attempt")
			device.worker += { registrar.deleteOrphans() }
		}
	}
}
