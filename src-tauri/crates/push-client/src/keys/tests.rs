use super::{ServerKeys, VapidKey};
use crate::attestation::keys_nonce;
use crate::test_support::{KEYS_NONCE, RELAY_KEY, VAPID_KEY};

#[test]
fn the_keys_body_parses_into_both_points() {
	let body = format!(
		r#"{{"relayKey":"{RELAY_KEY}","vapidKey":"{VAPID_KEY}","extra":1}}"#
	);
	let keys = ServerKeys::parse(body.as_bytes()).unwrap();
	assert_eq!(keys.relay_key.hex(), RELAY_KEY);
	assert_eq!(keys.vapid_key.base64url(), VAPID_KEY);
	assert_eq!(keys.vapid_key.bytes()[0], 0x04);
}

#[test]
fn the_keys_nonce_hashes_the_raw_relay_and_vapid_points() {
	let body =
		format!(r#"{{"relayKey":"{RELAY_KEY}","vapidKey":"{VAPID_KEY}"}}"#);
	let keys = ServerKeys::parse(body.as_bytes()).unwrap();
	assert_eq!(keys_nonce(&keys), KEYS_NONCE);
	assert_eq!(keys_nonce(&keys).len(), 56);
}

#[test]
fn a_keys_body_without_two_valid_points_is_refused() {
	for body in [
		"",
		"[]",
		r#"{"relayKey":"04ff","vapidKey":"x"}"#,
		&format!(r#"{{"relayKey":"{RELAY_KEY}"}}"#),
		&format!(r#"{{"relayKey":"{RELAY_KEY}","vapidKey":"BAAA"}}"#),
		&format!(r#"{{"relayKey":"{RELAY_KEY}","vapidKey":"{VAPID_KEY}="}}"#),
	] {
		assert_eq!(ServerKeys::parse(body.as_bytes()), None, "{body}");
	}
}

#[test]
fn a_vapid_key_must_be_an_uncompressed_curve_point() {
	assert!(VapidKey::from_base64url(VAPID_KEY).is_some());
	let mut off_curve = VapidKey::from_base64url(VAPID_KEY)
		.unwrap()
		.bytes()
		.to_vec();
	off_curve[64] ^= 1;
	let encoded = base64::Engine::encode(
		&base64::engine::general_purpose::URL_SAFE_NO_PAD,
		off_curve,
	);
	assert!(VapidKey::from_base64url(&encoded).is_none());
}
