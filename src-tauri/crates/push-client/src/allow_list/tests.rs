use release_signature::PublicKey;

use super::{is_image_digest, AllowList};
use crate::error::{PushError, Transient, VerificationFailure};
use crate::test_support::{
	allow_list, minisign, prehashed_minisign, release_key, signed_list, DIGEST,
	NEXT_DIGEST, OTHER_SEED, RELEASE_SEED,
};

fn release() -> PublicKey {
	PublicKey::from_published(&release_key(&RELEASE_SEED)).unwrap()
}

fn verified(body: &[u8]) -> Result<AllowList, PushError> {
	AllowList::verify_signed(body, &release())
}

#[test]
fn a_digest_is_a_lowercase_sha256_reference() {
	assert!(is_image_digest(DIGEST));
	for digest in [
		"",
		"sha256:",
		&DIGEST.to_uppercase(),
		&DIGEST.replace("sha256:", "sha512:"),
		&DIGEST[..DIGEST.len() - 1],
		&format!("{DIGEST}1"),
		&DIGEST.replacen('1', "g", 1),
	] {
		assert!(!is_image_digest(digest), "{digest}");
	}
}

#[test]
fn a_list_signed_by_the_release_key_verifies() {
	let list = verified(&allow_list(2, &[DIGEST, NEXT_DIGEST])).unwrap();
	assert_eq!(list, AllowList::new(2, &[DIGEST, NEXT_DIGEST]).unwrap());
	assert!(list.allows(NEXT_DIGEST));
}

#[test]
fn a_prehashed_signature_by_the_release_key_is_refused() {
	let list = format!(r#"{{"sequence":2,"digests":["{DIGEST}"]}}"#);
	let body = serde_json::json!({
		"list": list,
		"signature": prehashed_minisign(list.as_bytes(), super::FILE_NAME, &RELEASE_SEED),
	});
	assert_eq!(
		verified(body.to_string().as_bytes()),
		Err(VerificationFailure::AllowListSignature.into())
	);
}

#[test]
fn a_list_signed_by_any_other_key_is_a_verification_failure() {
	let list = r#"{"sequence":2,"digests":[]}"#;
	assert_eq!(
		verified(&signed_list(list, &OTHER_SEED)),
		Err(VerificationFailure::AllowListSignature.into())
	);
}

#[test]
fn an_edited_list_fails_its_signature() {
	let list = format!(r#"{{"sequence":2,"digests":["{DIGEST}"]}}"#);
	let edited = format!(r#"{{"sequence":2,"digests":["{NEXT_DIGEST}"]}}"#);
	let body = serde_json::json!({
		"list": edited,
		"signature": minisign(list.as_bytes(), super::FILE_NAME, &RELEASE_SEED),
	});
	assert_eq!(
		verified(body.to_string().as_bytes()),
		Err(VerificationFailure::AllowListSignature.into())
	);
}

#[test]
fn a_release_signature_for_another_file_is_refused() {
	let list = format!(r#"{{"sequence":2,"digests":["{DIGEST}"]}}"#);
	let body = serde_json::json!({
		"list": list,
		"signature": minisign(list.as_bytes(), "open-grind-v1.0.0-android.apk", &RELEASE_SEED),
	});
	assert_eq!(
		verified(body.to_string().as_bytes()),
		Err(VerificationFailure::AllowListSignature.into())
	);
}

#[test]
fn an_unreadable_response_is_transient() {
	for body in ["", "<html>", r#"{"list":"x"}"#] {
		assert_eq!(
			verified(body.as_bytes()),
			Err(Transient::MalformedResponse.into()),
			"{body}"
		);
	}
	assert_eq!(
		verified(&signed_list(
			r#"{"sequence":2,"digests":["latest"]}"#,
			&RELEASE_SEED
		)),
		Err(Transient::MalformedResponse.into())
	);
}

#[test]
fn only_a_newer_sequence_replaces_the_list() {
	let mut current = AllowList::new(5, &[DIGEST]).unwrap();
	current.adopt(AllowList::new(4, &[NEXT_DIGEST]).unwrap());
	current.adopt(AllowList::new(5, &[NEXT_DIGEST]).unwrap());
	assert!(current.allows(DIGEST));
	assert!(!current.allows(NEXT_DIGEST));

	current.adopt(AllowList::new(6, &[NEXT_DIGEST]).unwrap());
	assert!(current.allows(NEXT_DIGEST));
	assert!(!current.allows(DIGEST));
}
