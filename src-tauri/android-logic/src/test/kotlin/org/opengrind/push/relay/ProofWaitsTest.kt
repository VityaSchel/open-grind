package org.opengrind.push.relay

import java.util.concurrent.Executors
import java.util.concurrent.Future
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class ProofWaitsTest {
	private val started = TimeUnit.NANOSECONDS.toMillis(System.nanoTime())
	private val waits = Waits { TimeUnit.NANOSECONDS.toMillis(System.nanoTime()) - started + BOOTED_FOR_MS }
	private val thread = Executors.newSingleThreadExecutor()
	private val endless = listOf(
		Long.MAX_VALUE,
		Long.MAX_VALUE - 1,
		Long.MAX_VALUE - BOOTED_FOR_MS,
		Long.MAX_VALUE - BOOTED_FOR_MS + 1,
	)

	@After
	fun stop() {
		waits.cancel()
		thread.shutdownNow()
	}

	private fun assertStillWaiting(wait: Future<*>) {
		assertThrows(TimeoutException::class.java) { wait.get(50, TimeUnit.MILLISECONDS) }
	}

	@Test(timeout = 10_000)
	fun `a zero or negative wait is over at once`() {
		for (ms in listOf(0L, -1L, Long.MIN_VALUE)) {
			assertTrue(waits.pause(ms))
			assertNull(waits.proof(ms))
		}
	}

	@Test(timeout = 10_000)
	fun `a wait that was over from the start stays over while the clock runs`() {
		for (ms in listOf(0L, -1L, Long.MIN_VALUE + 1, Long.MIN_VALUE)) {
			var now = BOOTED_FOR_MS
			assertTrue(Waits { now++ }.pause(ms))
		}
	}

	@Test(timeout = 10_000)
	fun `a short wait ends by itself`() {
		assertNull(waits.proof(20))
	}

	@Test(timeout = 20_000)
	fun `the longest waits still wait, and end as soon as the answer comes`() {
		for (limit in endless) {
			waits.value = null
			val wait = thread.submit<String?> { waits.answer(limit) }
			assertStillWaiting(wait)
			waits.give("answer")
			assertEquals("answer", wait.get(5, TimeUnit.SECONDS))
		}
	}

	@Test(timeout = 20_000)
	fun `cancelling ends the longest pause`() {
		val pause = thread.submit<Boolean> { waits.pause(Long.MAX_VALUE) }
		assertStillWaiting(pause)
		waits.cancel()
		assertFalse(pause.get(5, TimeUnit.SECONDS))
	}

	@Test(timeout = 20_000)
	fun `only a proof signed by the setup's server ends the wait for it`() {
		val proof = RelayFixtures.signedBy(RelayFixtures.PROOF_JSON, RelayFixtures.REFERENCE_SCALAR)
		val content = RelayFixtures.PROOF_JSON.toByteArray() + RelayFixtures.bytes(proof.signatureHex())
		assertFalse(waits.proofArrived(content))
		waits.proofKeys = setOf(RelayFixtures.smallKey)
		assertFalse(waits.proofArrived(content))
		waits.proofKeys = setOf(RelayFixtures.referenceKey)
		assertTrue(waits.proofArrived(content))
		assertEquals(RelayFixtures.PROOF_CODE, waits.proof(Long.MAX_VALUE)?.code)
	}

	private fun proof(boot: RelayFixtures.Boot, code: String): ByteArray {
		val json = """{"type":"proof","ts":1793000000,"code":"$code"}"""
		return json.toByteArray() + RelayFixtures.bytes(boot.signs(json).signatureHex())
	}

	@Test(timeout = 20_000)
	fun `a proof counts for the key that signed it and no other`() {
		val (pinned, candidate, stranger) = RelayFixtures.boots
		val late = "AAECAwQFBgcICQoLDA0ODw"
		waits.proofKeys = setOf(pinned.relayKey, candidate.relayKey)
		assertFalse(waits.proofArrived(proof(stranger, RelayFixtures.PROOF_CODE)))
		assertTrue(waits.proofArrived(proof(candidate, RelayFixtures.PROOF_CODE)))
		assertTrue(waits.proofArrived(proof(pinned, late)))
		waits.proofKeys = setOf(candidate.relayKey)
		assertFalse(waits.proofArrived(proof(pinned, late)))
		assertEquals(RelayFixtures.PROOF_CODE, waits.proof(0L)?.code)
		waits.proofKeys = setOf(stranger.relayKey)
		assertNull(waits.proof(0L))
	}

	@Test(timeout = 20_000)
	fun `a skipped code is passed over until another one arrives`() {
		val signer = RelayFixtures.boots.first()
		val later = "AAECAwQFBgcICQoLDA0ODw"
		val skipping = setOf(RelayFixtures.PROOF_CODE)
		waits.proofKeys = setOf(signer.relayKey)
		assertTrue(waits.proofArrived(proof(signer, RelayFixtures.PROOF_CODE)))
		assertNull(waits.proof(20, skipping))
		assertTrue(waits.proofArrived(proof(signer, later)))
		assertEquals(later, waits.proof(0L, skipping)?.code)
	}

	@Test(timeout = 20_000)
	fun `an alarm of an earlier server is never taken for a proof`() {
		val signer = RelayFixtures.boots.first()
		val json = """{"type":"alarm","ts":1793000000,"reason":"policy:key","code":"${RelayFixtures.PROOF_CODE}"}"""
		waits.proofKeys = setOf(signer.relayKey)
		assertFalse(waits.proofArrived(json.toByteArray() + RelayFixtures.bytes(signer.signs(json).signatureHex())))
		assertNull(waits.proof(0L))
	}

	private class Waits(clock: () -> Long) : ProofWaits(clock) {
		var value: String? = null

		fun give(answer: String) = offer { value = answer }

		fun answer(timeoutMs: Long): String? = await(timeoutMs) { value }
	}

	private companion object {
		const val BOOTED_FOR_MS = 5_000_000L
	}
}
