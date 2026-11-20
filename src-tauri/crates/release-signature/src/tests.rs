use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};

use super::{prehash, Payload, Prehash, PublicKey, Rejection, Signed};

const LEGACY_FIXTURE_KEY: &str =
	"RWSjk6/ad1cYDP0N6Fhnt5A4vYn1O8fL/eRL9Et0WHl//wWk6abpxlmZ";
const LEGACY_FIXTURE_SIG: &str = concat!(
	"untrusted comment: signature from minisign secret key\n",
	"RWSjk6/ad1cYDErzFfQlVpro7JbdpQAcDHcLpEbJwhID43YvLKYryjDFhgXBmyClTo/KRnh/O61nKGosmRZVYbD9Q9z6iTOINw4=\n",
	"trusted comment: timestamp:1795201692\tfile:legacy.bin\n",
	"wOyB96vCNECV0XsezRhd2GSP61/3twqrcLonnogD4BhL2AIKHn66maLUqyg4MdjlxPr2gUa1k6D6TIj7fx9eCA==\n",
);
const LEGACY_FIXTURE_PAYLOAD: &[u8] =
	b"open grind minisign legacy fixture payload\n";
const DALEK_SEED: [u8; 32] = [7; 32];

const FIXTURE_KEY: [u8; 32] = [
	0x19, 0x04, 0xf9, 0xf8, 0xf7, 0x2b, 0x13, 0x7a, 0x57, 0xb9, 0x08, 0x9d,
	0xa1, 0xd3, 0x70, 0xcd, 0x52, 0x72, 0x5e, 0x3a, 0x36, 0x2c, 0x0d, 0xcd,
	0x17, 0x9f, 0x32, 0xfd, 0xa7, 0x25, 0x6e, 0x04,
];
const ED25519_BASEPOINT: [u8; 32] = [
	0x58, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
	0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
	0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66, 0x66,
];
const FIXTURE_SIG: &str = concat!(
	"untrusted comment: signature from minisign secret key\n",
	"RUSLj9c4YDP7Naa4D9oGc3q7ZYcdVRqD6P9jleWmkQpuPrRpsS2eTTkNNBkSjROggzLWWB9hYuIAN57EqlaOIxOMymvPgnlOcgY=\n",
	"trusted comment: timestamp:1785228644\tfile:small.bin\thashed\n",
	"BHscI+DKdBb/JhEfGGub+qV/6lL8eZ11cEt03OcDh7cPha6eRiOOdFLzpGw2veL4XO5Oj6MkvGKUb/jmXchwBQ==\n",
);
const FIXTURE_PAYLOAD: &[u8] = b"open grind minisign fixture payload\n";
const LARGE_FIXTURE_SIG: &str = concat!(
	"untrusted comment: signature from minisign secret key\n",
	"RUSLj9c4YDP7NR5SZ2ikhI7mPxFiuPRVCQE0fknx7ayRq/yd29HTbsdu+35fwXVfLHjC+XzWg8dy+3Xi3br2QaOrX8tpvtXY+As=\n",
	"trusted comment: timestamp:1785228644\tfile:large.bin\thashed\n",
	"leeLN7smLujB51XfNUxnS+zUDXFd3JrfA6c00Os36W6U4fns7LccITySwmHVnIv5rHYFUZW3em9bW01qxU+ZCA==\n",
);

fn published(algorithm: &[u8; 2], point: &[u8; 32]) -> String {
	let mut bytes = algorithm.to_vec();
	bytes.extend_from_slice(&[0; 8]);
	bytes.extend_from_slice(point);
	STANDARD.encode(bytes)
}

fn key(point: &[u8; 32]) -> PublicKey {
	PublicKey::from_published(&published(b"Ed", point)).unwrap()
}

fn large_fixture_payload() -> Vec<u8> {
	(0..200_000u32)
		.map(|i| ((i * 7 + 13) % 251) as u8)
		.collect()
}

fn verify(
	signature: &str,
	payload: &[u8],
	file: &str,
) -> Result<(), Rejection> {
	Signed {
		key: &key(&FIXTURE_KEY),
		signature,
		payload: Payload::Prehashed {
			digest: &prehash(payload),
		},
		file,
	}
	.verify()
}

fn verify_legacy(
	key: &PublicKey,
	signature: &str,
	content: &[u8],
	file: &str,
) -> Result<(), Rejection> {
	Signed {
		key,
		signature,
		payload: Payload::Legacy { content },
		file,
	}
	.verify()
}

fn legacy_fixture_key() -> PublicKey {
	PublicKey::from_published(LEGACY_FIXTURE_KEY).unwrap()
}

fn dalek_signature(algorithm: &[u8; 2], signed: &[u8], file: &str) -> String {
	let key = SigningKey::from_bytes(&DALEK_SEED);
	let signature = key.sign(signed).to_bytes();
	let mut blob = algorithm.to_vec();
	blob.extend_from_slice(&[0; 8]);
	blob.extend_from_slice(&signature);
	let trusted = format!("timestamp:1790000000\tfile:{file}");
	let mut comment = signature.to_vec();
	comment.extend_from_slice(trusted.as_bytes());
	format!(
		"untrusted comment: test\n{}\ntrusted comment: {trusted}\n{}\n",
		STANDARD.encode(blob),
		STANDARD.encode(key.sign(&comment).to_bytes())
	)
}

fn dalek_key() -> PublicKey {
	let point = SigningKey::from_bytes(&DALEK_SEED).verifying_key();
	key(point.as_bytes())
}

#[test]
fn verifies_a_real_minisign_signature() {
	verify(FIXTURE_SIG, FIXTURE_PAYLOAD, "small.bin")
		.expect("genuine minisign signature must verify");
}

#[test]
fn digests_a_large_payload_the_same_as_minisign_does() {
	let large = large_fixture_payload();
	verify(LARGE_FIXTURE_SIG, &large, "large.bin")
		.expect("a large payload must digest the same as minisign does");

	let mut tampered = large;
	let last = tampered.len() - 1;
	tampered[last] ^= 1;
	assert_eq!(
		verify(LARGE_FIXTURE_SIG, &tampered, "large.bin"),
		Err(Rejection::PayloadMismatch)
	);
}

#[test]
fn a_digest_fed_in_chunks_equals_the_one_shot_digest() {
	let large = large_fixture_payload();
	let mut digest = Prehash::default();
	for chunk in large.chunks(4096) {
		digest.update(chunk);
	}
	assert_eq!(digest.hashed(), large.len() as u64);
	assert_eq!(digest.finish(), prehash(&large));
}

#[test]
fn rejects_a_tampered_payload() {
	let mut tampered = FIXTURE_PAYLOAD.to_vec();
	tampered[0] ^= 1;
	let rejection = verify(FIXTURE_SIG, &tampered, "small.bin").unwrap_err();
	assert_eq!(rejection, Rejection::PayloadMismatch);
	assert!(rejection.to_string().contains("does not match"));
}

#[test]
fn rejects_a_signature_made_by_any_other_key() {
	let rejection = Signed {
		key: &key(&ED25519_BASEPOINT),
		signature: FIXTURE_SIG,
		payload: Payload::Prehashed {
			digest: &prehash(FIXTURE_PAYLOAD),
		},
		file: "small.bin",
	}
	.verify()
	.unwrap_err();
	assert_eq!(rejection, Rejection::PayloadMismatch);
}

#[test]
fn rejects_a_genuine_signature_for_a_different_file() {
	let rejection = verify(
		FIXTURE_SIG,
		FIXTURE_PAYLOAD,
		"open-grind-v9.9.9-android.apk",
	)
	.unwrap_err();
	assert_eq!(rejection, Rejection::DifferentFile);
	assert!(rejection.to_string().contains("different file"));
}

#[test]
fn rejects_an_edited_trusted_comment() {
	let renamed = FIXTURE_SIG.replacen("file:small.bin", "file:other", 1);
	let rejection = verify(&renamed, FIXTURE_PAYLOAD, "other").unwrap_err();
	assert_eq!(rejection, Rejection::TrustedCommentMismatch);
	assert!(rejection.to_string().contains("trusted comment"));
}

#[test]
fn rejects_a_signature_with_the_global_signature_stripped() {
	let two_lines: Vec<&str> = FIXTURE_SIG.lines().take(2).collect();
	assert_eq!(
		verify(&two_lines.join("\n"), FIXTURE_PAYLOAD, "small.bin"),
		Err(Rejection::MissingTrustedComment)
	);
}

#[test]
fn rejects_the_legacy_whole_file_algorithm() {
	let line = FIXTURE_SIG.lines().nth(1).unwrap();
	let mut blob = STANDARD.decode(line).unwrap();
	blob[..2].copy_from_slice(b"Ed");
	let downgraded = FIXTURE_SIG.replacen(line, &STANDARD.encode(&blob), 1);

	let rejection =
		verify(&downgraded, FIXTURE_PAYLOAD, "small.bin").unwrap_err();
	assert_eq!(rejection, Rejection::NotPrehashed);
	assert!(rejection.to_string().contains("prehashed"));
}

#[test]
fn verifies_a_real_minisign_legacy_signature() {
	verify_legacy(
		&legacy_fixture_key(),
		LEGACY_FIXTURE_SIG,
		LEGACY_FIXTURE_PAYLOAD,
		"legacy.bin",
	)
	.expect("genuine legacy minisign signature must verify");
}

#[test]
fn verifies_a_legacy_signature_made_with_ed25519_dalek() {
	let content = br#"{"sequence":1,"digests":[]}"#;
	verify_legacy(
		&dalek_key(),
		&dalek_signature(b"Ed", content, "push-allowlist.json"),
		content,
		"push-allowlist.json",
	)
	.expect("a legacy signature over the file bytes must verify");
}

#[test]
fn legacy_mode_refuses_a_prehashed_signature() {
	let rejection = Signed {
		key: &key(&FIXTURE_KEY),
		signature: FIXTURE_SIG,
		payload: Payload::Legacy {
			content: FIXTURE_PAYLOAD,
		},
		file: "small.bin",
	}
	.verify()
	.unwrap_err();
	assert_eq!(rejection, Rejection::NotLegacy);
	assert!(rejection.to_string().contains("legacy"));

	let content = b"allow-list";
	assert_eq!(
		verify_legacy(
			&dalek_key(),
			&dalek_signature(b"ED", &prehash(content), "push-allowlist.json"),
			content,
			"push-allowlist.json",
		),
		Err(Rejection::NotLegacy)
	);
}

#[test]
fn prehashed_mode_refuses_a_real_legacy_signature() {
	let rejection = Signed {
		key: &legacy_fixture_key(),
		signature: LEGACY_FIXTURE_SIG,
		payload: Payload::Prehashed {
			digest: &prehash(LEGACY_FIXTURE_PAYLOAD),
		},
		file: "legacy.bin",
	}
	.verify()
	.unwrap_err();
	assert_eq!(rejection, Rejection::NotPrehashed);
}

#[test]
fn a_legacy_signature_checks_content_file_and_comment() {
	let key = legacy_fixture_key();
	let mut tampered = LEGACY_FIXTURE_PAYLOAD.to_vec();
	tampered[0] ^= 1;
	assert_eq!(
		verify_legacy(&key, LEGACY_FIXTURE_SIG, &tampered, "legacy.bin"),
		Err(Rejection::PayloadMismatch)
	);
	assert_eq!(
		verify_legacy(
			&key,
			LEGACY_FIXTURE_SIG,
			LEGACY_FIXTURE_PAYLOAD,
			"push-allowlist.json"
		),
		Err(Rejection::DifferentFile)
	);
	let renamed = LEGACY_FIXTURE_SIG.replacen(
		"file:legacy.bin",
		"file:push-allowlist.json",
		1,
	);
	assert_eq!(
		verify_legacy(
			&key,
			&renamed,
			LEGACY_FIXTURE_PAYLOAD,
			"push-allowlist.json"
		),
		Err(Rejection::TrustedCommentMismatch)
	);
	assert_eq!(
		verify_legacy(
			&dalek_key(),
			LEGACY_FIXTURE_SIG,
			LEGACY_FIXTURE_PAYLOAD,
			"legacy.bin"
		),
		Err(Rejection::PayloadMismatch)
	);
}

#[test]
fn a_legacy_signature_relabeled_as_prehashed_fails_the_digest() {
	let line = LEGACY_FIXTURE_SIG.lines().nth(1).unwrap();
	let mut blob = STANDARD.decode(line).unwrap();
	blob[..2].copy_from_slice(b"ED");
	let relabeled =
		LEGACY_FIXTURE_SIG.replacen(line, &STANDARD.encode(&blob), 1);
	let rejection = Signed {
		key: &legacy_fixture_key(),
		signature: &relabeled,
		payload: Payload::Prehashed {
			digest: &prehash(LEGACY_FIXTURE_PAYLOAD),
		},
		file: "legacy.bin",
	}
	.verify()
	.unwrap_err();
	assert_eq!(rejection, Rejection::PayloadMismatch);
}

#[test]
fn rejects_anything_that_is_not_a_signature() {
	for text in ["", "not a signature", "untrusted comment: x\nnot base64!\n"] {
		assert!(verify(text, b"x", "x").is_err(), "accepted {text}");
	}
}

#[test]
fn anything_that_is_not_a_42_byte_minisign_key_is_refused() {
	for value in ["", "not base64!", "aGVsbG8=", "RWRelease"] {
		assert!(
			PublicKey::from_published(value).is_none(),
			"accepted {value}"
		);
	}
}

#[test]
fn a_key_for_another_algorithm_is_refused() {
	assert!(
		PublicKey::from_published(&published(b"ED", &FIXTURE_KEY)).is_none()
	);
}
