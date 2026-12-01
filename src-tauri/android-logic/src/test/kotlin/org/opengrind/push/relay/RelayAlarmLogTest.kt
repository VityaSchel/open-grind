package org.opengrind.push.relay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.opengrind.push.MemoryPreferences

class RelayAlarmLogTest {
	private val store = MemoryPreferences()
	private val alarms = RelayAlarmLog(store)

	@Test
	fun `no alarm is recorded at first`() {
		assertNull(alarms.latest())
	}

	@Test
	fun `an alarm is kept with when the server raised it and when it arrived`() {
		alarms.record(RelayAlarm(ts = 1_793_000_000, reason = "policy:key"), received = 1_793_000_005)
		assertEquals(AlarmRecord("policy:key", ts = 1_793_000_000, received = 1_793_000_005), alarms.latest())
		assertEquals(AlarmRecord("policy:key", ts = 1_793_000_000, received = 1_793_000_005), RelayAlarmLog(store).latest())
	}

	@Test
	fun `a later alarm replaces the record and an earlier one does not`() {
		alarms.record(RelayAlarm(ts = 1_793_000_000, reason = "policy:key"), received = 1_793_000_001)
		alarms.record(RelayAlarm(ts = 1_793_000_100, reason = "decrypt:revoked"), received = 1_793_000_101)
		alarms.record(RelayAlarm(ts = 1_793_000_050, reason = "provider:unknown-digest"), received = 1_793_000_200)
		assertEquals(AlarmRecord("decrypt:revoked", ts = 1_793_000_100, received = 1_793_000_101), alarms.latest())
	}

	@Test
	fun `a duplicate alarm keeps the latest arrival`() {
		alarms.record(RelayAlarm(ts = 1_793_000_000, reason = "policy:key"), received = 1_793_000_001)
		alarms.record(RelayAlarm(ts = 1_793_000_000, reason = "policy:key"), received = 1_793_000_009)
		assertEquals(AlarmRecord("policy:key", ts = 1_793_000_000, received = 1_793_000_009), alarms.latest())
	}

	@Test
	fun `an alarm is unsettled from its own record until it is settled, and stays on record after`() {
		assertFalse(alarms.unsettled())
		val writes = store.writes
		alarms.record(RelayAlarm(ts = 1_793_000_000, reason = "policy:key"), received = 1_793_000_001)
		assertEquals(1, store.writes - writes)
		assertTrue(RelayAlarmLog(store).unsettled())
		alarms.settle()
		assertFalse(RelayAlarmLog(store).unsettled())
		assertEquals(AlarmRecord("policy:key", ts = 1_793_000_000, received = 1_793_000_001), alarms.latest())
	}

	@Test
	fun `an alarm older than the one on record is unsettled too`() {
		alarms.record(RelayAlarm(ts = 1_793_000_100, reason = "policy:key"), received = 1_793_000_101)
		alarms.settle()
		alarms.record(RelayAlarm(ts = 1_793_000_050, reason = "decrypt:revoked"), received = 1_793_000_200)
		assertTrue(alarms.unsettled())
		assertEquals(AlarmRecord("policy:key", ts = 1_793_000_100, received = 1_793_000_101), alarms.latest())
	}

	@Test
	fun `a partial record reads as no alarm`() {
		store.values["reason"] = "policy:key"
		assertNull(alarms.latest())
	}
}
