package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.opengrind.push.MemoryPreferences
import org.opengrind.push.PreferenceEdit
import org.opengrind.push.PreferenceStore
import org.opengrind.push.RelayCommitment
import org.opengrind.push.RelayOutcome
import org.opengrind.push.RelayStop
import org.opengrind.push.relay.PairingBench.Companion.NOW
import org.opengrind.push.relay.PairingBench.Companion.PROFILE

class RelayAlarmCrashTest {
	private val alarm =
		RelayFixtures.signedBy("""{"type":"alarm","ts":$NOW,"reason":"policy:key"}""", RelayFixtures.REFERENCE_SCALAR)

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
					profileId = PROFILE,
					fcmToken = TOKEN,
					enrollment = RelayFixtures.enrollment(),
					resyncTs = NOW,
				),
			)
			paired.recordRegistered(TOKEN)
			paired.queueUnenroll(RelayRecord(RelayFixtures.SMALL_P256DH, RelayFixtures.AUTH))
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

	private fun runsToTheEnd(run: () -> Unit): Boolean = try {
		run()
		true
	} catch (e: Killed) {
		false
	}

	private fun stepsOf(device: Device, run: Process.() -> Unit): Int = Process(device).apply(run).steps

	private fun assertStopped(device: Device, label: String) {
		val after = Process(device)
		assertNull(label, after.ledger.instance())
		assertNull(label, after.ledger.relayKey())
		assertNull(label, after.ledger.fcmToken())
		assertFalse(label, after.alarms.unsettled())
		assertNotNull(label, after.alarms.latest())
		assertEquals(label, emptySet<String>(), device.tokensAtGrindr)
		assertNull(label, after.ledger.orphans())
		assertEquals(label, emptySet<RelayRecord>(), after.ledger.orphanedRecords())
		for (effect in listOf("unregister distributor relay-a", "cancel jobs", "leave relay")) {
			assertTrue("$label: $effect", effect in device.effects)
		}
		assertEquals(label, RelayOutcome.Unpaired, after.registrar.register())
		assertEquals(label, emptySet<String>(), device.tokensAtGrindr)
		assertEquals(label, RelayStop.Alarm, after.ledger.takeStop())
	}

	@Test
	fun `an alarm that is never interrupted stops the pairing`() {
		val device = Device()
		assertTrue(stepsOf(device) { killSwitch.fireOn(alarm) } >= 10)
		assertStopped(device, "uninterrupted")
	}

	@Test
	fun `recording the alarm durably is the first thing that happens`() {
		val device = Device()
		val before = device.pairing.values.toMap()
		assertFalse(runsToTheEnd { Process(device, killBefore = 2).killSwitch.fireOn(alarm) })
		assertEquals(before, device.pairing.values.toMap())
		assertEquals(emptyList<String>(), device.effects)
		assertTrue(Process(device).alarms.unsettled())
	}

	@Test
	fun `an alarm whose process died before recording it is acted on when it is delivered again`() {
		val device = Device()
		assertFalse(runsToTheEnd { Process(device, killBefore = 1).killSwitch.fireOn(alarm) })
		assertNull(Process(device).alarms.latest())
		Process(device).killSwitch.fireOn(alarm)
		assertStopped(device, "redelivered")
	}

	@Test
	fun `the next start finishes an alarm killed at any step after its record`() {
		val steps = stepsOf(Device()) { killSwitch.fireOn(alarm) }
		for (kill in 2..steps) {
			val device = Device()
			assertFalse(runsToTheEnd { Process(device, killBefore = kill).killSwitch.fireOn(alarm) })
			Process(device).killSwitch.finishAlarm()
			assertStopped(device, "killed before step $kill of $steps")
		}
	}

	@Test
	fun `a start killed while finishing an alarm leaves it to the start after`() {
		val steps = stepsOf(Device()) { killSwitch.fireOn(alarm) }
		for (kill in 2..steps) {
			var again = 1
			while (true) {
				val device = Device()
				runsToTheEnd { Process(device, killBefore = kill).killSwitch.fireOn(alarm) }
				val finished = runsToTheEnd { Process(device, killBefore = again).killSwitch.finishAlarm() }
				Process(device).killSwitch.finishAlarm()
				assertStopped(device, "killed before step $kill, then before step $again")
				if (finished) break
				again++
			}
			assertTrue("the restart after step $kill was never killed", again > 1)
		}
	}

	@Test
	fun `no unenroll reaches the server that raised the alarm, even before the next start has run`() {
		val steps = stepsOf(Device()) { killSwitch.fireOn(alarm) }
		for (kill in 2..steps) {
			val device = Device()
			runsToTheEnd { Process(device, killBefore = kill).killSwitch.fireOn(alarm) }
			val job = Process(device)
			val server = FakeServer()
			RelayMaintenance(job.ledger, server, job.alarms).unenrollOrphans()
			assertEquals("killed before step $kill of $steps", emptyList<String>(), server.calls)
		}
	}

	@Test
	fun `once the next start has run, the server that raised the alarm has no pairing to reach`() {
		val steps = stepsOf(Device()) { killSwitch.fireOn(alarm) }
		for (kill in 2..steps) {
			val device = Device()
			runsToTheEnd { Process(device, killBefore = kill).killSwitch.fireOn(alarm) }
			val start = Process(device)
			start.killSwitch.finishAlarm()
			val server = FakeServer()
			val maintenance = RelayMaintenance(start.ledger, server, start.alarms)
			assertEquals(Upkeep.Done, maintenance.check(force = true))
			assertEquals(RelayOutcome.Done, maintenance.unenrollOrphans())
			assertEquals(emptyList<String>(), server.calls)
		}
	}

	@Test
	fun `a pairing the user makes after a finished alarm survives every later start`() {
		val device = Device()
		Process(device).killSwitch.fireOn(alarm)
		val later = Device()
		device.pairing.values.putAll(later.pairing.values)
		repeat(2) { Process(device).killSwitch.finishAlarm() }
		assertEquals("relay-a", Process(device).ledger.instance())
		assertNotNull(Process(device).alarms.latest())
	}

	private companion object {
		const val TOKEN = "id:t1"
	}
}
