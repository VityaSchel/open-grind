package org.opengrind.push.relay

import java.math.BigInteger
import java.security.AlgorithmParameters
import java.security.KeyFactory
import java.security.PrivateKey
import java.security.Signature
import java.security.spec.ECGenParameterSpec
import java.security.spec.ECParameterSpec
import java.security.spec.ECPrivateKeySpec

internal object RelayFixtures {
	const val REFERENCE_SCALAR = "c9afa9d845ba75166b5c215767b1d6934e50c3db36e89b127b8a622b120f6721"
	const val REFERENCE_PUBLIC = "04" +
		"60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb6" +
		"7903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299"
	const val SMALL_PUBLIC = "04" +
		"dc7cecff045d94a8b74b34e397899baef9c22554d69132621005aeb8ba473a30" +
		"6396e07f1b9f5eb7bc1aa09437b9abf61646722972a80b187d56e600e96f1248"

	const val PUSH_JSON = """{"type":"push","ts":1793000000,"data":{"body":"hey"}}"""
	const val RESYNC_JSON = """{"type":"resync","ts":1793000000,"fcmToken":"fid:APA91bX",""" +
		""""relayKey":"$REFERENCE_PUBLIC"}"""

	const val PROOF_CODE = "EBESExQVFhcYGRobHB0eHw"
	const val PROOF_JSON = """{"type":"proof","ts":1793000000,"code":"$PROOF_CODE"}"""

	const val SERVER = "https://push.opengrind.org"
	const val ENDPOINT = "https://push.example.net/up/AbC?x=1"
	const val P256DH = "BGD-1LolWp0xyWHrdMY1bWjASbiSO2H6bOZpYi5g8p-2eQP-EAi4vJmkGunpVii8ZPLxsgwtfp9Rd6PClNRGIpk"
	const val SMALL_P256DH = "BNx87P8EXZSot0s045eJm675wiVU1pEyYhAFrri6RzowY5bgfxufXre8GqCUN7mr9hZGcilyqAsYfVbmAOlvEkg"
	const val AUTH = "AAECAwQFBgcICQoLDA0ODw"

	const val VAPID = P256DH
	const val OTHER_VAPID = SMALL_P256DH

	val referenceKey: RelayKey = RelayKey.ofHex(REFERENCE_PUBLIC)!!
	val smallKey: RelayKey = RelayKey.ofHex(SMALL_PUBLIC)!!

	val boots = listOf(
		Boot(
			REFERENCE_SCALAR,
			REFERENCE_PUBLIC,
		),
		Boot(
			"0000000000000000000000000000000000000000000000000000000000000002",
			"04" +
				"7cf27b188d034f7e8a52380304b51ac3c08969e277f21b35a60b48fc47669978" +
				"07775510db8ed040293d9ac69f7430dbba7dade63ce982299e04b79d227873d1",
		),
		Boot(
			"0000000000000000000000000000000000000000000000000000000000000003",
			"04" +
				"5ecbe4d1a6330a44c8f7ef951d4bf165e6c6b721efada985fb41661bc6e7fd6c" +
				"8734640c4998ff7e374b06ce1a64a2ecd82ab036384fb83d9a79b127a27d5032",
		),
	)

	fun bytes(hex: String): ByteArray = Hex.decode(hex)!!

	fun enrollment(to: String = ENDPOINT): RelayEnrollment = RelayEnrollment.of(to, P256DH, AUTH)!!

	fun envelope(json: String, signatureHex: String) =
		SignedEnvelope(json.toByteArray(Charsets.UTF_8), bytes(signatureHex))

	fun unsigned(json: String) = SignedEnvelope(json.toByteArray(Charsets.UTF_8), ByteArray(64))

	fun privateKey(scalarHex: String): PrivateKey = privateKey(BigInteger(scalarHex, 16))

	fun privateKey(scalar: ByteArray): PrivateKey = privateKey(BigInteger(1, scalar))

	fun rawSignature(json: ByteArray, key: PrivateKey): ByteArray {
		val signer = Signature.getInstance("SHA256withECDSAinP1363Format")
		signer.initSign(key)
		signer.update("open-grind envelope v1\u0000".toByteArray(Charsets.US_ASCII))
		signer.update(json)
		return signer.sign()
	}

	fun signedBy(json: String, scalarHex: String): SignedEnvelope {
		val bytes = json.toByteArray(Charsets.UTF_8)
		return SignedEnvelope(bytes, rawSignature(bytes, privateKey(scalarHex)))
	}

	class Boot(val scalar: String, publicKeyHex: String) {
		val relayKey: RelayKey = RelayKey.ofHex(publicKeyHex)!!

		fun keys(vapidKey: String = VAPID) = ServerKeys(relayKey, vapidKey)

		fun signs(json: String): SignedEnvelope = signedBy(json, scalar)

		fun resync(ts: Long, fcmToken: String): SignedEnvelope =
			signs("""{"type":"resync","ts":$ts,"fcmToken":"$fcmToken","relayKey":"${relayKey.hex}"}""")
	}

	private fun privateKey(scalar: BigInteger): PrivateKey {
		val parameters = AlgorithmParameters.getInstance("EC")
		parameters.init(ECGenParameterSpec("secp256r1"))
		val spec = ECPrivateKeySpec(scalar, parameters.getParameterSpec(ECParameterSpec::class.java))
		return KeyFactory.getInstance("EC").generatePrivate(spec)
	}
}
