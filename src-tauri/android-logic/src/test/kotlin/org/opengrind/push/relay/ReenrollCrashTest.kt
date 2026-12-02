package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.Parameterized
import org.opengrind.push.relay.PairingBench.Companion.PROFILE
import org.opengrind.push.relay.ReenrollDevice.Companion.OLD

@RunWith(Parameterized::class)
class ReenrollCrashTest(private val restarts: Int) {
	private val record = RelayFixtures.enrollment().record

	private fun restarted(): ReenrollDevice {
		val device = ReenrollDevice(attested = restarts > 0)
		for (boot in 1 until restarts) {
			device.server.restart(RelayFixtures.boots[boot].keys())
			device.server.googleIsSlow = true
			ReenrollProcess(device).reenrolls()
			assertEquals(RelayFixtures.boots[boot].relayKey, ReenrollProcess(device).ledger.candidate())
		}
		device.server.googleIsSlow = false
		device.server.restart(RelayFixtures.boots[restarts].keys())
		return device
	}

	private fun run(process: ReenrollProcess): Boolean = try {
		process.reenrolls()
		true
	} catch (e: Killed) {
		false
	}

	private fun killedBefore(step: Int): ReenrollDevice {
		val device = restarted()
		assertTrue("step $step", !run(ReenrollProcess(device, killBefore = step)))
		device.worker.clear()
		return device
	}

	private fun steps(): Int = ReenrollProcess(restarted()).apply { reenrolls() }.steps

	private fun assertTracked(device: ReenrollDevice, label: String) {
		val ledger = ReenrollProcess(device).ledger
		assertTrue("$label: ${device.grindr.live.keys} of ${ledger.everyToken()}", ledger.everyToken().containsAll(device.grindr.live.keys))
		assertEquals(label, emptyList<String>(), device.grindr.deletedInUse)
	}

	private fun assertConverged(device: ReenrollDevice, label: String) {
		val ledger = ReenrollProcess(device).ledger
		val token = ledger.fcmToken()
		assertEquals(label, device.server.records[record], token)
		assertEquals(label, mapOf(token to PROFILE), device.grindr.live)
		assertEquals(label, setOf(token), ledger.registered())
		assertEquals(label, emptySet<String>(), ledger.pendingDelete())
		assertEquals(label, device.server.serverKeys.relayKey, ledger.relayKey())
		assertNull(label, ledger.candidate())
		assertNull(label, ledger.broken())
		assertNull(label, ledger.orphans())
		assertEquals(label, 1, device.server.records.size)
		assertEquals(label, emptyList<String>(), device.grindr.deletedInUse)
	}

	@Test
	fun `an enrollment that is never interrupted converges`() {
		val device = restarted()
		ReenrollProcess(device).reenrolls()
		assertConverged(device, "uninterrupted")
		assertTrue(steps() >= 15)
	}

	@Test
	fun `a process killed at any step converges at the next hourly checks`() {
		for (step in 1..steps()) {
			val device = killedBefore(step)
			assertTracked(device, "killed before step $step")
			repeat(2) { ReenrollProcess(device).reenrolls() }
			assertConverged(device, "killed before step $step")
		}
	}

	@Test
	fun `a process killed at any step converges through its own job when one is left`() {
		for (step in 1..steps()) {
			val device = killedBefore(step)
			ReenrollProcess(device).jobRuns()
			assertTracked(device, "killed before step $step, then its job")
			repeat(2) { ReenrollProcess(device).reenrolls() }
			assertConverged(device, "killed before step $step, then its job")
		}
	}

	@Test
	fun `a process killed again while recovering still converges`() {
		for (first in 1..steps()) {
			var second = 1
			while (true) {
				val device = killedBefore(first)
				val finished = run(ReenrollProcess(device, killBefore = second))
				device.worker.clear()
				assertTracked(device, "killed before step $first, then $second")
				repeat(2) { ReenrollProcess(device).reenrolls() }
				assertConverged(device, "killed before step $first, then $second")
				if (finished) break
				second++
			}
			assertTrue("the recovery after step $first was never killed", second > 1)
		}
	}

	@Test
	fun `a wake killed at any step leaves the pairing to the hourly check`() {
		for (step in 1..3) {
			val device = restarted()
			val process = ReenrollProcess(device, killBefore = step)
			try {
				process.flow.woken()
			} catch (e: Killed) {
				assertEquals(OLD, ReenrollProcess(device).ledger.fcmToken())
			}
			ReenrollProcess(device).reenrolls()
			assertConverged(device, "wake killed before step $step")
		}
	}

	companion object {
		@JvmStatic
		@Parameterized.Parameters(name = "attested restarts {0}")
		fun restarts() = listOf(0, 1, 2)
	}
}
