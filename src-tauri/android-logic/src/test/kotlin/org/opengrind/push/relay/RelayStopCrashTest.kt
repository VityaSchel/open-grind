package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized
import org.opengrind.push.MemoryPreferences
import org.opengrind.push.PreferenceEdit
import org.opengrind.push.PreferenceStore
import org.opengrind.push.RelayCommitment
import org.opengrind.push.RelayOutcome
import org.opengrind.push.RelayStop
import org.opengrind.push.relay.PairingBench.Companion.NOW
import org.opengrind.push.relay.PairingBench.Companion.PROFILE

@RunWith(Parameterized::class)
class RelayStopCrashTest(private val attested: Boolean) {
	private class Killed : Error()

	private class Device {
		val pairing = MemoryPreferences()
		val alarms = MemoryPreferences()
		val effects = mutableListOf<String>()
		val tokensAtGrindr = mutableSetOf(TOKEN)

		init {
			val paired = RelayLedger(pairing, nowSeconds = { NOW })
			paired.commit(
				RelayCommitment(
					instance = "relay-a",
					relayKeyHex = RelayFixtures.REFERENCE_PUBLIC,
					vapidKey = RelayFixtures.VAPID,
					profileId = PROFILE,
					fcmToken = TOKEN,
					enrollment = RelayFixtures.enrollment(),
					resyncTs = NOW,
				),
			)
			paired.recordRegistered(TOKEN)
			paired.queueUnenroll(QUEUED)
		}
	}

	private class Process(private val device: Device, private val killBefore: Int? = null) {
		var steps = 0
			private set

		val ledger = RelayLedger(Killable(device.pairing), nowSeconds = { NOW })
		val alarms = RelayAlarmLog(Killable(device.alarms))
		private val grindr = object : RelayTokenRegistry {
			override fun register(token: String, profileId: String): RelayAnswer {
				device.tokensAtGrindr += token
				return RelayAnswer.Accepted
			}

			override fun unregister(token: String, profileId: String): RelayAnswer {
				device.tokensAtGrindr -= token
				return RelayAnswer.Accepted
			}
		}
		val registrar = RelayRegistrar(ledger, grindr)
		val killSwitch = RelayKillSwitch(ledger, Effects(), alarms, nowSeconds = { NOW })

		private fun step() {
			steps++
			if (steps == killBefore) throw Killed()
		}

		private fun effect(name: String) {
			step()
			device.effects += name
		}

		private inner class Killable(private val store: PreferenceStore) : PreferenceStore by store {
			override fun edit(changes: PreferenceEdit.() -> Unit) {
				step()
				store.edit(changes)
			}
		}

		private inner class Effects : RelayShutdown {
			override fun abortSetup() = effect("abort setup")

			override fun cancelJobs() = effect("cancel jobs")

			override fun unregisterDistributor(instance: String) = effect("unregister distributor $instance")

			override fun scheduleOrphanCleanup() = effect("schedule orphan cleanup")

			override fun leaveRelay() = effect("leave relay")

			override fun deleteOrphansPromptly() {
				effect("attempt")
				registrar.deleteOrphansPromptly(BoundedCalls { it.run() }) { 0L }
			}
		}
	}

	private enum class Trigger(val stop: RelayStop, val fire: RelayKillSwitch.() -> Boolean) {
		Alarm(RelayStop.Alarm, { fireOn(ALARM) }),
		Unverified(RelayStop.Unverified, { fireOn(Upkeep.Unverified) }),
		Outdated(RelayStop.Outdated, { fireOn(Upkeep.Outdated) }),
	}

	private fun steps(trigger: Trigger): Int = Process(Device()).apply { trigger.fire(killSwitch) }.steps

	private fun finishes(run: () -> Unit): Boolean = try {
		run()
		true
	} catch (e: Killed) {
		false
	}

	private fun killed(trigger: Trigger, step: Int): Device {
		val device = Device()
		assertFalse(finishes { trigger.fire(Process(device, killBefore = step).killSwitch) })
		return device
	}

	private fun eachKillAfterTheRecord(check: (trigger: Trigger, step: Int) -> Unit) {
		for (trigger in Trigger.entries) {
			val steps = steps(trigger)
			assertTrue("$trigger has only $steps steps", steps >= 8)
			for (step in 2..steps) check(trigger, step)
		}
	}

	private fun assertStopped(device: Device, trigger: Trigger, label: String) {
		val after = Process(device)
		assertNull(label, after.ledger.instance())
		assertNull(label, after.ledger.relayKey())
		assertNull(label, after.ledger.fcmToken())
		assertFalse(label, after.alarms.unsettled())
		assertNull(label, after.ledger.unfinishedStop())
		assertEquals(label, emptySet<String>(), device.tokensAtGrindr)
		assertNull(label, after.ledger.orphans())
		for (effect in listOf("unregister distributor relay-a", "cancel jobs", "leave relay")) {
			assertTrue("$label: $effect", effect in device.effects)
		}
		assertEquals(label, RelayOutcome.Unpaired, after.registrar.register())
		assertEquals(label, emptySet<String>(), device.tokensAtGrindr)
		val alarmed = trigger == Trigger.Alarm
		assertEquals(label, alarmed, after.alarms.latest() != null)
		assertEquals(label, if (alarmed) emptySet() else setOf(QUEUED), after.ledger.orphanedRecords())
		assertEquals(label, trigger.stop, after.ledger.takeStop())
	}

	@Test
	fun `a stop that is never interrupted stops the pairing`() {
		for (trigger in Trigger.entries) {
			val device = Device()
			assertTrue(trigger.fire(Process(device).killSwitch))
			assertStopped(device, trigger, "$trigger uninterrupted")
		}
	}

	@Test
	fun `recording why durably is the first thing that happens`() {
		for (trigger in Trigger.entries) {
			val device = killed(trigger, step = 2)
			assertEquals(emptyList<String>(), device.effects)
			assertEquals("relay-a", Process(device).ledger.instance())
			assertEquals(setOf(TOKEN), device.tokensAtGrindr)
			val recorded = Process(device)
			assertTrue("$trigger", recorded.alarms.unsettled() || recorded.ledger.unfinishedStop() == trigger.stop)
		}
	}

	@Test
	fun `a process killed before it recorded anything leaves the pairing to the next alarm or check`() {
		for (trigger in Trigger.entries) {
			val device = killed(trigger, step = 1)
			assertEquals(emptyList<String>(), device.effects)
			assertNull(Process(device).alarms.latest())
			trigger.fire(Process(device).killSwitch)
			assertStopped(device, trigger, "$trigger delivered again")
		}
	}

	@Test
	fun `the next start finishes a stop killed at any step after its record`() {
		eachKillAfterTheRecord { trigger, step ->
			val device = killed(trigger, step)
			Process(device).killSwitch.settled()
			assertStopped(device, trigger, "$trigger killed before step $step")
		}
	}

	@Test
	fun `a start killed while finishing a stop leaves it to the start after`() {
		eachKillAfterTheRecord { trigger, step ->
			var again = 1
			while (true) {
				val device = killed(trigger, step)
				val finished = finishes { Process(device, killBefore = again).killSwitch.settled() }
				Process(device).killSwitch.settled()
				assertStopped(device, trigger, "$trigger killed before step $step, then before step $again")
				if (finished) break
				again++
			}
			assertTrue("$trigger: the start after step $step was never killed", again > 1)
		}
	}

	@Test
	fun `no unenroll reaches the server that raised the alarm, even before the next start has run`() {
		for (step in 2..steps(Trigger.Alarm)) {
			val job = Process(killed(Trigger.Alarm, step))
			val server = FakeServer(attested)
			RelayMaintenance(job.ledger, server, job.alarms).unenrollOrphans()
			assertEquals("killed before step $step", emptyList<String>(), server.calls)
		}
	}

	@Test
	fun `once the next start has run, the server that raised the alarm has no pairing to reach`() {
		for (step in 2..steps(Trigger.Alarm)) {
			val start = Process(killed(Trigger.Alarm, step))
			start.killSwitch.settled()
			val server = FakeServer(attested)
			val maintenance = RelayMaintenance(start.ledger, server, start.alarms)
			assertEquals(Upkeep.Done, maintenance.check(force = true))
			assertEquals(RelayOutcome.Done, maintenance.unenrollOrphans())
			assertEquals(emptyList<String>(), server.calls)
		}
	}

	private val failedChecks = mapOf(
		Trigger.Unverified to ServerOutcome.Unverified,
		Trigger.Outdated to ServerOutcome.Outdated,
	)

	@Test
	fun `no unenroll reaches the server that failed the check, even before the next start has run`() {
		for (trigger in failedChecks.keys) {
			for (step in 2..steps(trigger)) {
				val job = Process(killed(trigger, step))
				val server = FakeServer(attested)
				RelayMaintenance(job.ledger, StopGate(server, job.killSwitch), job.alarms).unenrollOrphans()
				assertEquals("$trigger killed before step $step", emptyList<String>(), server.calls)
				assertEquals("$trigger killed before step $step", setOf(QUEUED), job.ledger.orphanedRecords())
			}
		}
	}

	@Test
	fun `once the next start has run, the server that failed the check has no pairing to reach and keeps its queue`() {
		for ((trigger, outcome) in failedChecks) {
			for (step in 2..steps(trigger)) {
				val start = Process(killed(trigger, step))
				start.killSwitch.settled()
				val server = FakeServer(attested).apply { unenroll = { ServerReply(outcome) } }
				val maintenance = RelayMaintenance(start.ledger, StopGate(server, start.killSwitch), start.alarms)
				assertEquals(Upkeep.Done, maintenance.check(force = true))
				assertEquals(emptyList<String>(), server.calls)
				assertEquals(RelayOutcome.Done, maintenance.unenrollOrphans())
				assertEquals(setOf(QUEUED), start.ledger.orphanedRecords())
			}
		}
	}

	@Test
	fun `a failed check that lands on a half finished stop of another finishes both`() {
		for ((first, second) in listOf(Trigger.Unverified to Trigger.Outdated, Trigger.Outdated to Trigger.Unverified)) {
			for (step in 2..steps(first)) {
				val device = killed(first, step)
				val restarted = Process(device)
				second.fire(restarted.killSwitch)
				restarted.killSwitch.settled()
				assertNull(restarted.ledger.instance())
				assertNull(restarted.ledger.unfinishedStop())
				assertEquals(emptySet<String>(), device.tokensAtGrindr)
				assertEquals(setOf(QUEUED), restarted.ledger.orphanedRecords())
				assertNotNull(restarted.ledger.takeStop())
			}
		}
	}

	@Test
	fun `a pairing the user makes after a finished stop survives every later start`() {
		for (trigger in Trigger.entries) {
			val device = Device()
			trigger.fire(Process(device).killSwitch)
			device.pairing.values.putAll(Device().pairing.values)
			repeat(2) { Process(device).killSwitch.settled() }
			assertEquals("relay-a", Process(device).ledger.instance())
			assertEquals(trigger == Trigger.Alarm, Process(device).alarms.latest() != null)
		}
	}

	@Test
	fun `an alarm that lands on a half finished verification failure finishes both`() {
		for (step in 2..steps(Trigger.Unverified)) {
			val device = killed(Trigger.Unverified, step)
			val restarted = Process(device)
			restarted.killSwitch.fireOn(ALARM)
			restarted.killSwitch.settled()
			assertNull(restarted.ledger.instance())
			assertNull(restarted.ledger.unfinishedStop())
			assertFalse(restarted.alarms.unsettled())
			assertEquals(emptySet<String>(), device.tokensAtGrindr)
			assertNotNull(restarted.ledger.takeStop())
		}
	}

	companion object {
		private const val TOKEN = "id:t1"
		private val QUEUED = RelayRecord(RelayFixtures.SMALL_P256DH, RelayFixtures.AUTH)
		private val ALARM = RelayFixtures.signedBy(
			"""{"type":"alarm","ts":$NOW,"reason":"policy:key"}""",
			RelayFixtures.REFERENCE_SCALAR,
		)

		@JvmStatic
		@Parameterized.Parameters(name = "attested {0}")
		fun servers() = listOf(false, true)
	}
}
