use std::collections::BTreeMap;

use boring2::ecdsa::EcdsaSig;
use boring2::sha::sha256;

use super::SignedEnvelope;
use crate::hex;
use crate::message::RelayMessage;
use crate::seen::seen_remember;
use crate::test_support::{
	bytes, private_key, raw_signature, reference_key, resync_json, small_key,
	AUTH_SECRET, P256DH, PUSH_JSON, REFERENCE_SCALAR,
};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;

const PUSH_SIGNATURE: &str = concat!(
	"8639a403579a14449dc091aaf049f2d67ee4257aed709c56304b49ba3496b80c",
	"c1fa54b1e08d766215eab0da9302de593167c45852c62f66be77320202e2229a",
);
const RESYNC_SIGNATURE: &str = concat!(
	"e82bc3281ded233295ff9ade775cec8cf541f1abb76bcb898247e2da282ddf8e",
	"25909b3c1978910885ee71acfad967a91592c81a850260074ec426318792c983",
);
const R_LEADING_ZERO: &str = concat!(
	"002344e55b273f9deaf876aa44d33754527e8cf521004be8280d1e7216ac865f",
	"631a54ae6461088eb10e7095eb96ba9b25ec7cc22ed2df52067271757716c3e5",
);
const S_LEADING_ZERO: &str = concat!(
	"47b19bbc16fce426c4ff1dc9718a68311329b92c00241fcc0525c97235ebf05a",
	"002c743da4e04e645fcf1166515fbf1c308a47effc5af8eeaee100ffa3d6625c",
);
const R_ZERO_THEN_HIGH_BYTE: &str = concat!(
	"00abb63bd6539897523655b9debd38a6aa58c13f5cf04589ba17af036fd6a8f7",
	"017f62c5ddf09bb9875b6310001eda0e59b6983f2fcb50ab8f22c42b719dc5c5",
);
const S_ZERO_THEN_HIGH_BYTE: &str = concat!(
	"a49110620dacc5f5235435eca3155c4b1df96ada323300d33b657576bf13f543",
	"00a208b2ab700256c0a573645ddc200b63b6f341495b0e0f63105cafc3ccfc5e",
);
const R_TWO_LEADING_ZEROS: &str = concat!(
	"0000b7c92ca98c5fa75291f3d23048ce9a35ad5c1fb09a294ba54b8f8d2c515e",
	"7a06f27acbd20b526e73556d37419a7685ff6b357580f000bc00a66f9baff589",
);
const GO_ESCAPED_PUSH_JSON: &str = concat!(
	r#"{"type":"push","ts":1793000000,"data":{"body":""#,
	"\x5cu003c3 \x5cu0026 \x5cu2028 é",
	r#""}}"#,
);
const GO_ESCAPED_PUSH_JSON_HEX: &str = concat!(
	"7b2274797065223a2270757368222c227473223a313739333030303030302c",
	"2264617461223a7b22626f6479223a225c753030336333205c7530303236205c753230323820c3a9227d7d",
);
const GO_ESCAPED_PUSH_SIGNATURE: &str = concat!(
	"d81069996c57fa14ccf4dd2383399d51088b2761c83886d7e94a7ffc7f060c24",
	"0e0c8561ef3e6b43965b6b73f5f9568762da3ccd9f66438f999524c317679520",
);
const DECODED_BODY: &str = "<3 & \u{2028} é";

fn envelope(json: &str, signature_hex: &str) -> SignedEnvelope {
	SignedEnvelope {
		json: json.as_bytes().to_vec(),
		signature: bytes(signature_hex).try_into().unwrap(),
	}
}

fn push(signature_hex: &str) -> SignedEnvelope {
	envelope(PUSH_JSON, signature_hex)
}

fn signed_by_reference(json: &str) -> SignedEnvelope {
	let key = private_key(&bytes(REFERENCE_SCALAR));
	SignedEnvelope {
		json: json.as_bytes().to_vec(),
		signature: raw_signature(json.as_bytes(), &key),
	}
}

fn push_of(body: &str) -> Option<RelayMessage> {
	Some(RelayMessage::Push {
		ts: 1793000000,
		data: BTreeMap::from([("body".to_owned(), body.to_owned())]),
	})
}

#[test]
fn the_reference_push_envelope_verifies_under_the_relay_key() {
	assert!(push(PUSH_SIGNATURE).verify(&reference_key()));
}

#[test]
fn the_reference_resync_envelope_verifies_under_the_relay_key() {
	assert!(envelope(&resync_json(), RESYNC_SIGNATURE).verify(&reference_key()));
}

#[test]
fn an_r_with_a_leading_zero_byte_verifies() {
	assert!(push(R_LEADING_ZERO).verify(&reference_key()));
}

#[test]
fn an_s_with_a_leading_zero_byte_verifies() {
	assert!(push(S_LEADING_ZERO).verify(&reference_key()));
}

#[test]
fn an_r_of_a_zero_byte_then_a_high_byte_verifies() {
	assert!(push(R_ZERO_THEN_HIGH_BYTE).verify(&reference_key()));
}

#[test]
fn an_s_of_a_zero_byte_then_a_high_byte_verifies() {
	assert!(push(S_ZERO_THEN_HIGH_BYTE).verify(&reference_key()));
}

#[test]
fn an_r_with_two_leading_zero_bytes_verifies() {
	assert!(push(R_TWO_LEADING_ZEROS).verify(&reference_key()));
}

#[test]
fn a_changed_json_byte_fails_verification() {
	let tampered = PUSH_JSON.replace("hey", "hex");
	assert!(!envelope(&tampered, PUSH_SIGNATURE).verify(&reference_key()));
}

#[test]
fn json_that_differs_only_by_whitespace_or_key_order_fails_verification() {
	let spaced = PUSH_JSON.replace(',', ", ");
	let reordered = r#"{"ts":1793000000,"type":"push","data":{"body":"hey"}}"#;
	assert!(!envelope(&spaced, PUSH_SIGNATURE).verify(&reference_key()));
	assert!(!envelope(reordered, PUSH_SIGNATURE).verify(&reference_key()));
}

#[test]
fn a_changed_signature_byte_fails_verification() {
	for index in [0, 31, 32, 63] {
		let mut changed = push(PUSH_SIGNATURE);
		changed.signature[index] ^= 0x01;
		assert!(!changed.verify(&reference_key()), "byte {index}");
	}
}

#[test]
fn a_signature_from_the_relay_key_fails_under_another_key() {
	assert!(!push(PUSH_SIGNATURE).verify(&small_key()));
}

#[test]
fn the_resync_signature_does_not_verify_the_push_body() {
	assert!(!push(RESYNC_SIGNATURE).verify(&reference_key()));
}

#[test]
fn a_signature_of_zeros_or_of_all_ones_fails_without_panicking() {
	for filler in [0x00, 0xff] {
		let envelope = SignedEnvelope {
			json: PUSH_JSON.as_bytes().to_vec(),
			signature: [filler; 64],
		};
		assert!(!envelope.verify(&reference_key()));
	}
}

#[test]
fn the_signing_domain_is_part_of_the_signed_bytes() {
	let key = private_key(&bytes(REFERENCE_SCALAR));
	let signature =
		EcdsaSig::sign(&sha256(PUSH_JSON.as_bytes()), &key).unwrap();
	let mut raw = [0u8; 64];
	raw[..32].copy_from_slice(&signature.r().to_vec_padded(32).unwrap());
	raw[32..].copy_from_slice(&signature.s().to_vec_padded(32).unwrap());
	let undomained = SignedEnvelope {
		json: PUSH_JSON.as_bytes().to_vec(),
		signature: raw,
	};
	assert!(!undomained.verify(&reference_key()));
}

#[test]
fn json_is_verified_as_received_with_go_escapes_left_in_place() {
	let envelope = signed_by_reference(GO_ESCAPED_PUSH_JSON);
	let decoded_json = format!(
		r#"{{"type":"push","ts":1793000000,"data":{{"body":"{DECODED_BODY}"}}}}"#
	);
	assert!(envelope.verify(&reference_key()));
	assert_eq!(envelope.message(), push_of(DECODED_BODY));
	let decoded = SignedEnvelope {
		json: decoded_json.into_bytes(),
		signature: envelope.signature,
	};
	assert!(!decoded.verify(&reference_key()));
}

#[test]
fn the_push_go_marshaled_with_escaped_characters_verifies_under_the_go_signature_and_decodes(
) {
	assert_eq!(
		hex::encode(GO_ESCAPED_PUSH_JSON.as_bytes()),
		GO_ESCAPED_PUSH_JSON_HEX
	);
	let envelope = envelope(GO_ESCAPED_PUSH_JSON, GO_ESCAPED_PUSH_SIGNATURE);
	assert!(envelope.verify(&reference_key()));
	assert_eq!(envelope.message(), push_of(DECODED_BODY));
}

#[test]
fn split_keeps_the_last_64_bytes_as_the_signature_and_the_rest_as_json() {
	let plaintext = [PUSH_JSON.as_bytes(), &bytes(PUSH_SIGNATURE)].concat();
	let envelope = SignedEnvelope::split(&plaintext).unwrap();
	assert_eq!(envelope.signature_hex(), PUSH_SIGNATURE);
	assert!(envelope.verify(&reference_key()));
	assert_eq!(envelope.message(), push_of("hey"));
}

#[test]
fn a_signed_message_of_a_type_nobody_knows_splits_and_verifies_and_is_no_message(
) {
	let json = r#"{"type":"alarm","ts":1793000000,"reason":"provider:unknown-digest"}"#;
	let key = private_key(&bytes(REFERENCE_SCALAR));
	let plaintext =
		[json.as_bytes(), &raw_signature(json.as_bytes(), &key)].concat();
	let envelope = SignedEnvelope::split(&plaintext).unwrap();
	assert!(envelope.verify(&reference_key()));
	assert!(!envelope.verify(&small_key()));
	assert_eq!(envelope.message(), None);
}

#[test]
fn a_signed_reenroll_splits_verifies_and_decodes() {
	let json = r#"{"type":"reenroll","ts":1793000000}"#;
	let key = private_key(&bytes(REFERENCE_SCALAR));
	let plaintext =
		[json.as_bytes(), &raw_signature(json.as_bytes(), &key)].concat();
	let envelope = SignedEnvelope::split(&plaintext).unwrap();
	assert!(envelope.verify(&reference_key()));
	assert!(!envelope.verify(&small_key()));
	assert_eq!(
		envelope.message(),
		Some(RelayMessage::Reenroll { ts: 1793000000 })
	);
}

#[test]
fn split_accepts_more_than_64_and_at_most_2816_bytes() {
	assert_eq!(SignedEnvelope::split(&[]), None);
	assert_eq!(SignedEnvelope::split(&[0; 64]), None);
	assert!(SignedEnvelope::split(&[0; 65]).is_some());
	assert!(SignedEnvelope::split(&[0; 2816]).is_some());
	assert_eq!(SignedEnvelope::split(&[0; 2817]), None);
}

#[test]
fn the_smallest_envelope_has_one_json_byte() {
	let plaintext = [&[0x7b][..], &[0xab; 64]].concat();
	let envelope = SignedEnvelope::split(&plaintext).unwrap();
	assert_eq!(envelope.signature_hex(), "ab".repeat(64));
	assert_eq!(envelope.message(), None);
}

#[test]
fn split_copies_the_plaintext_so_later_changes_do_not_affect_the_envelope() {
	let mut plaintext = [PUSH_JSON.as_bytes(), &bytes(PUSH_SIGNATURE)].concat();
	let envelope = SignedEnvelope::split(&plaintext).unwrap();
	plaintext.fill(0);
	assert!(envelope.verify(&reference_key()));
}

#[test]
fn a_signed_forgotten_splits_verifies_decodes_and_repeats_in_the_seen_ring() {
	let p256dh = URL_SAFE_NO_PAD.decode(P256DH).unwrap();
	let auth = URL_SAFE_NO_PAD.decode(AUTH_SECRET).unwrap();
	let json = RelayMessage::forgotten_json(1793000000, &p256dh, &auth);
	let key = private_key(&bytes(REFERENCE_SCALAR));
	let plaintext =
		[json.as_bytes(), &raw_signature(json.as_bytes(), &key)].concat();
	let envelope = SignedEnvelope::split(&plaintext).unwrap();
	assert!(envelope.verify(&reference_key()));
	assert!(!envelope.verify(&small_key()));
	assert!(envelope
		.message()
		.is_some_and(|message| message.forgets(&p256dh, &auth)));

	let first = seen_remember(&[], &envelope.signature_hex());
	assert!(!first.repeated);
	assert!(seen_remember(&first.ring, &envelope.signature_hex()).repeated);

	let mut tampered = plaintext.clone();
	tampered[json.find("1793").unwrap()] = b'2';
	assert!(!SignedEnvelope::split(&tampered)
		.unwrap()
		.verify(&reference_key()));
}
