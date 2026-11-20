use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::LazyLock;

pub use release_signature::Prehash;
use release_signature::{Payload, PublicKey, Signed};

use super::error::UpdateError;
use crate::hex::hex;

const RELEASE_KEY: &str =
	"RWReleaseOpenGrindurRQcmR+NovOaU5IEU3LM5l6TcXJvOGYw2m4O+";

fn reject(reason: &str) -> UpdateError {
	UpdateError::Signature(reason.to_owned())
}

static PINNED_KEY: LazyLock<Option<PublicKey>> =
	LazyLock::new(|| PublicKey::from_published(RELEASE_KEY));

pub fn verify_digest(
	signature: &str,
	digest: &[u8],
	expected_file: &str,
) -> Result<String, UpdateError> {
	let key = super::dev::release_key()
		.or(*PINNED_KEY)
		.ok_or_else(|| reject("the pinned release key is malformed"))?;
	Signed {
		key: &key,
		signature,
		payload: Payload::Prehashed { digest },
		file: expected_file,
	}
	.verify()
	.map_err(|rejection| reject(&rejection.to_string()))?;
	Ok(hex(digest))
}

pub fn sync_prehash(
	digest: &mut Prehash,
	payload: &Path,
	upto: u64,
) -> Result<(), UpdateError> {
	if digest.hashed() == upto {
		return Ok(());
	}
	*digest = Prehash::default();
	if upto == 0 {
		return Ok(());
	}

	let mut file = File::open(payload)?;
	let mut buf = [0u8; 64 * 1024];
	while digest.hashed() < upto {
		let want = ((upto - digest.hashed()) as usize).min(buf.len());
		let read = file.read(&mut buf[..want])?;
		if read == 0 {
			return Err(reject("staged payload is shorter than it claims"));
		}
		digest.update(&buf[..read]);
	}
	Ok(())
}

#[cfg(test)]
pub fn verify_detached(
	signature: &str,
	payload: &Path,
	expected_file: &str,
) -> Result<String, UpdateError> {
	verify_digest(signature, &prehash(payload)?, expected_file)
}

pub fn payload_digest(payload: &Path) -> Result<String, UpdateError> {
	Ok(hex(&prehash(payload)?))
}

fn prehash(payload: &Path) -> Result<Vec<u8>, UpdateError> {
	let mut digest = Prehash::default();
	sync_prehash(&mut digest, payload, std::fs::metadata(payload)?.len())?;
	Ok(digest.finish())
}

#[cfg(test)]
mod tests {
	use std::io::Write;

	use base64::engine::general_purpose::STANDARD;
	use base64::Engine;

	use super::*;

	fn published_keys(doc: &str) -> Vec<&str> {
		doc.split(|c: char| c.is_whitespace() || c == ';' || c == '`')
			.filter(|token| token.starts_with("RW") && token.len() == 56)
			.collect()
	}

	#[test]
	fn every_documented_copy_of_the_release_key_matches_the_pin() {
		for (name, doc) in [
			("KEYS.md", include_str!("../../../../KEYS.md")),
			("BUILDING.md", include_str!("../../../../BUILDING.md")),
		] {
			let keys = published_keys(doc);
			assert!(!keys.is_empty(), "{name} publishes no minisign key");
			for key in keys {
				assert_eq!(key, RELEASE_KEY, "stale release key in {name}");
			}
		}
	}

	#[test]
	fn the_pinned_key_is_a_usable_ed25519_point() {
		assert!(PINNED_KEY.is_some());
	}

	fn payload(bytes: &[u8]) -> std::path::PathBuf {
		let path = std::env::temp_dir().join(format!(
			"open-grind-verify-{}-{:?}",
			std::process::id(),
			std::thread::current().id()
		));
		let mut file = File::create(&path).unwrap();
		file.write_all(bytes).unwrap();
		path
	}

	const FIXTURE_SIG: &str = concat!(
        "untrusted comment: signature from minisign secret key\n",
        "RUSLj9c4YDP7Naa4D9oGc3q7ZYcdVRqD6P9jleWmkQpuPrRpsS2eTTkNNBkSjROggzLWWB9hYuIAN57EqlaOIxOMymvPgnlOcgY=\n",
        "trusted comment: timestamp:1785228644\tfile:small.bin\thashed\n",
        "BHscI+DKdBb/JhEfGGub+qV/6lL8eZ11cEt03OcDh7cPha6eRiOOdFLzpGw2veL4XO5Oj6MkvGKUb/jmXchwBQ==\n",
    );
	const FIXTURE_PAYLOAD: &[u8] = b"open grind minisign fixture payload\n";

	fn large_payload() -> Vec<u8> {
		(0..200_000u32)
			.map(|i| ((i * 7 + 13) % 251) as u8)
			.collect()
	}

	#[test]
	fn digests_a_payload_larger_than_one_read() {
		let large = large_payload();
		assert_eq!(
			prehash(&payload(&large)).unwrap(),
			release_signature::prehash(&large)
		);

		let mut tampered = large.clone();
		let last = tampered.len() - 1;
		tampered[last] ^= 1;
		assert_ne!(
			prehash(&payload(&tampered)).unwrap(),
			release_signature::prehash(&large)
		);
	}

	#[test]
	fn resumes_a_digest_from_the_staged_prefix() {
		let large = large_payload();
		let path = payload(&large);
		let mut digest = Prehash::default();
		digest.update(b"stale bytes from another attempt");
		sync_prehash(&mut digest, &path, 100_000).unwrap();
		assert_eq!(digest.hashed(), 100_000);
		assert_eq!(
			digest.finish(),
			release_signature::prehash(&large[..100_000])
		);
	}

	#[test]
	fn a_staged_payload_shorter_than_claimed_is_refused() {
		let path = payload(b"short");
		let error =
			sync_prehash(&mut Prehash::default(), &path, 10).unwrap_err();
		assert_eq!(
			error,
			UpdateError::Signature(
				"staged payload is shorter than it claims".into()
			)
		);
	}

	#[test]
	fn rejects_a_signature_made_by_any_other_key() {
		let error = verify_detached(
			FIXTURE_SIG,
			&payload(FIXTURE_PAYLOAD),
			"small.bin",
		)
		.unwrap_err();
		match error {
			UpdateError::Signature(reason) => {
				assert!(reason.contains("does not match"))
			}
			other => panic!("unexpected error: {other:?}"),
		}
	}

	#[test]
	fn release_artifacts_refuse_a_legacy_signature() {
		let line = FIXTURE_SIG.lines().nth(1).unwrap();
		let mut blob = STANDARD.decode(line).unwrap();
		blob[..2].copy_from_slice(b"Ed");
		let legacy = FIXTURE_SIG.replacen(line, &STANDARD.encode(&blob), 1);
		let error =
			verify_detached(&legacy, &payload(FIXTURE_PAYLOAD), "small.bin")
				.unwrap_err();
		match error {
			UpdateError::Signature(reason) => {
				assert!(reason.contains("prehashed"), "{reason}")
			}
			other => panic!("unexpected error: {other:?}"),
		}
	}

	#[test]
	fn rejects_anything_that_is_not_a_signature() {
		for text in
			["", "not a signature", "untrusted comment: x\nnot base64!\n"]
		{
			let error = verify_detached(text, &payload(b"x"), "x").unwrap_err();
			assert!(
				matches!(error, UpdateError::Signature(_)),
				"accepted {text}"
			);
		}
	}
}
