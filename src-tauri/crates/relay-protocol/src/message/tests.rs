use std::collections::BTreeMap;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use boring2::sha::sha256;

use super::{
	forgotten_enrollment, is_fresh, is_registrable_token, RelayMessage,
};
use crate::test_support::{
	reference_key, resync_json, AUTH_SECRET, NOW, OTHER_P256DH, P256DH,
	PUSH_JSON, REFERENCE_PUBLIC,
};

fn message(json: &str) -> Option<RelayMessage> {
	RelayMessage::parse(json.as_bytes())
}

fn resync(fcm_token: &str, key: &str) -> Option<RelayMessage> {
	message(&format!(
		r#"{{"type":"resync","ts":1793000000,"fcmToken":"{fcm_token}","relayKey":"{key}"}}"#
	))
}

const PROOF_CODE: &str = "BTBZMqHH6r4Tts7J_aSIgg";

fn proof_json(code: &str) -> String {
	format!(r#"{{"type":"proof","ts":1793000000,"code":"{code}"}}"#)
}

fn push(ts: i64, entries: &[(&str, &str)]) -> Option<RelayMessage> {
	Some(RelayMessage::Push {
		ts,
		data: entries
			.iter()
			.map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
			.collect::<BTreeMap<_, _>>(),
	})
}

#[test]
fn a_push_carries_its_timestamp_in_seconds_and_its_data() {
	assert_eq!(message(PUSH_JSON), push(1793000000, &[("body", "hey")]));
}

#[test]
fn a_push_with_empty_data_has_no_entries() {
	let json = r#"{"type":"push","ts":1793000000,"data":{}}"#;
	assert_eq!(message(json), push(1793000000, &[]));
}

#[test]
fn data_values_that_are_not_strings_are_skipped() {
	let json = concat!(
		r#"{"type":"push","ts":1,"data":{"title":"Viktor","count":3,"none":null,"#,
		r#""flag":true,"nested":{"a":"b"},"list":["x"]}}"#,
	);
	assert_eq!(message(json), push(1, &[("title", "Viktor")]));
}

#[test]
fn a_timestamp_beyond_the_32_bit_range_is_read_whole() {
	let json = r#"{"type":"push","ts":4102444800,"data":{}}"#;
	assert_eq!(message(json).map(|message| message.ts()), Some(4102444800));
}

#[test]
fn unknown_fields_are_ignored() {
	let json = r#"{"type":"push","ts":7,"data":{"body":"hey"},"extra":{"x":1},"fcmToken":"f:x"}"#;
	assert_eq!(message(json), push(7, &[("body", "hey")]));
}

#[test]
fn a_resync_carries_the_new_token_and_the_relay_key_it_was_signed_with() {
	assert_eq!(
		message(&resync_json()),
		Some(RelayMessage::Resync {
			ts: 1793000000,
			fcm_token: "fid:APA91bX".to_owned(),
			relay_key: reference_key(),
		})
	);
}

#[test]
fn a_resync_with_an_uppercase_relay_key_reads_as_the_same_key() {
	let Some(RelayMessage::Resync { relay_key, .. }) =
		resync("fid:x", &REFERENCE_PUBLIC.to_uppercase())
	else {
		panic!("not a resync");
	};
	assert_eq!(relay_key, reference_key());
}

#[test]
fn an_unknown_or_missing_type_is_not_a_message() {
	for json in [
		r#"{"type":"ping","ts":1,"data":{}}"#,
		r#"{"type":"PUSH","ts":1,"data":{}}"#,
		r#"{"ts":1,"data":{}}"#,
		r#"{"type":1,"ts":1,"data":{}}"#,
	] {
		assert_eq!(message(json), None, "{json}");
	}
}

#[test]
fn malformed_json_is_not_a_message() {
	for json in [
		"",
		" ",
		"{",
		"}",
		"null",
		"[]",
		r#"["push"]"#,
		r#""push""#,
		r#"{"type":"push","ts":1,"data":{}"#,
		"\u{0}",
	] {
		assert_eq!(message(json), None, "{json:?}");
	}
}

#[test]
fn invalid_utf8_is_read_with_replacement_characters_as_kotlin_does() {
	let json = b"{\"type\":\"push\",\"ts\":1,\"data\":{\"body\":\"a\xffb\"}}";
	assert_eq!(
		RelayMessage::parse(json),
		push(1, &[("body", "a\u{fffd}b")])
	);
}

#[test]
fn a_missing_or_non_integer_timestamp_is_not_a_message() {
	let timestamps = [
		None,
		Some(r#""1793000000""#),
		Some("1793000000.5"),
		Some("1.7e9"),
		Some("true"),
		Some("null"),
		Some("99999999999999999999"),
		Some("-0"),
	];
	for ts in timestamps {
		let field = ts.map_or(String::new(), |ts| format!(r#""ts":{ts},"#));
		let json = format!(r#"{{"type":"push",{field}"data":{{}}}}"#);
		assert_eq!(message(&json), None, "{ts:?}");
	}
}

#[test]
fn a_push_without_a_data_object_is_not_a_message() {
	for json in [
		r#"{"type":"push","ts":1}"#,
		r#"{"type":"push","ts":1,"data":"body"}"#,
		r#"{"type":"push","ts":1,"data":null}"#,
		r#"{"type":"push","ts":1,"data":[]}"#,
	] {
		assert_eq!(message(json), None, "{json}");
	}
}

#[test]
fn a_resync_whose_token_grindr_would_not_accept_is_not_a_message() {
	for token in [
		"",
		"fid",
		":APA91bX",
		"fid:",
		"fid :APA91bX",
		"fid:APA 91",
		"fid:\x5cu00e9",
		r"fid:\n",
	] {
		assert_eq!(resync(token, REFERENCE_PUBLIC), None, "{token}");
	}
}

#[test]
fn a_resync_with_a_missing_or_non_string_token_is_not_a_message() {
	let missing = format!(
		r#"{{"type":"resync","ts":1,"relayKey":"{REFERENCE_PUBLIC}"}}"#
	);
	let number = format!(
		r#"{{"type":"resync","ts":1,"fcmToken":42,"relayKey":"{REFERENCE_PUBLIC}"}}"#
	);
	assert_eq!(message(&missing), None);
	assert_eq!(message(&number), None);
}

#[test]
fn a_resync_with_an_invalid_relay_key_is_not_a_message() {
	let key = REFERENCE_PUBLIC;
	let last = if key.ends_with('0') { "1" } else { "0" };
	let off_curve = format!("{}{last}", &key[..129]);
	let keys = [
		String::new(),
		key[..128].to_owned(),
		format!("02{}", &key[2..66]),
		off_curve,
		format!("zz{}", &key[2..]),
	];
	for candidate in keys {
		assert_eq!(resync("fid:x", &candidate), None, "{candidate}");
	}
	assert_eq!(
		message(r#"{"type":"resync","ts":1,"fcmToken":"fid:x"}"#),
		None
	);
	assert_eq!(
		message(r#"{"type":"resync","ts":1,"fcmToken":"fid:x","relayKey":7}"#),
		None
	);
}

#[test]
fn a_proof_carries_its_timestamp_and_its_code() {
	let proof = message(&proof_json(PROOF_CODE));
	assert_eq!(
		proof,
		Some(RelayMessage::Proof {
			ts: 1793000000,
			code: PROOF_CODE.to_owned(),
		})
	);
	assert_eq!(proof.map(|proof| proof.ts()), Some(1793000000));
}

#[test]
fn a_proof_code_of_16_zero_bytes_is_valid() {
	let code = "AAAAAAAAAAAAAAAAAAAAAA";
	assert_eq!(
		message(&proof_json(code)),
		Some(RelayMessage::Proof {
			ts: 1793000000,
			code: code.to_owned(),
		})
	);
}

#[test]
fn a_proof_code_of_21_or_23_characters_is_not_a_message() {
	for code in [&PROOF_CODE[..21], &format!("{PROOF_CODE}A")] {
		assert_eq!(message(&proof_json(code)), None, "{code}");
	}
}

#[test]
fn a_padded_proof_code_is_not_a_message() {
	for code in [
		format!("{}=", &PROOF_CODE[..21]),
		format!("{PROOF_CODE}="),
		format!("{PROOF_CODE}=="),
	] {
		assert_eq!(message(&proof_json(&code)), None, "{code}");
	}
}

#[test]
fn a_proof_code_in_the_standard_base64_alphabet_is_not_a_message() {
	for code in [PROOF_CODE.replace('_', "/"), PROOF_CODE.replace('_', "+")] {
		assert_eq!(message(&proof_json(&code)), None, "{code}");
	}
}

#[test]
fn a_proof_code_whose_last_character_carries_extra_bits_is_not_a_message() {
	for last in ['h', 'B', 'R', 'f', '_'] {
		let code = format!("{}{last}", &PROOF_CODE[..21]);
		assert_eq!(message(&proof_json(&code)), None, "{code}");
	}
}

#[test]
fn a_proof_code_with_other_characters_is_not_a_message() {
	for code in [
		format!("{} ", &PROOF_CODE[..21]),
		format!("{}.", &PROOF_CODE[..21]),
		format!("{}é", &PROOF_CODE[..20]),
		String::new(),
	] {
		assert_eq!(message(&proof_json(&code)), None, "{code:?}");
	}
}

#[test]
fn a_proof_with_a_missing_or_non_string_code_is_not_a_message() {
	for json in [
		r#"{"type":"proof","ts":1793000000}"#,
		r#"{"type":"proof","ts":1793000000,"code":1234}"#,
		r#"{"type":"proof","ts":1793000000,"code":null}"#,
		r#"{"type":"proof","ts":1793000000,"code":["BTBZMqHH6r4Tts7J_aSIgg"]}"#,
	] {
		assert_eq!(message(json), None, "{json}");
	}
}

#[test]
fn a_proof_with_a_missing_or_non_integer_timestamp_is_not_a_message() {
	for ts in [
		None,
		Some("1793000000.5"),
		Some("1.7e9"),
		Some(r#""1793000000""#),
	] {
		let field = ts.map_or(String::new(), |ts| format!(r#""ts":{ts},"#));
		let json =
			format!(r#"{{"type":"proof",{field}"code":"{PROOF_CODE}"}}"#);
		assert_eq!(message(&json), None, "{ts:?}");
	}
}

#[test]
fn a_firebase_token_with_an_installation_id_before_the_colon_is_registrable() {
	assert!(is_registrable_token("fEJ0SZYSQm-bC1Zq:APA91bHqR-3xY_0"));
	assert!(is_registrable_token("a:b"));
}

#[test]
fn colons_after_the_first_belong_to_the_rest_of_the_token() {
	assert!(is_registrable_token("fid:APA91b:extra"));
	assert!(is_registrable_token("fid::"));
}

#[test]
fn a_token_without_an_id_without_a_rest_or_without_a_colon_is_not_registrable()
{
	for token in ["", ":", "fid", ":APA91bX", "fid:"] {
		assert!(!is_registrable_token(token), "{token}");
	}
}

#[test]
fn a_token_with_spaces_control_characters_or_non_ascii_characters_is_not_registrable(
) {
	for token in [
		"fid :x",
		"fid: x",
		"fid:x ",
		"fid:x\n",
		"fid:x\t",
		"fid:\u{7f}",
		"fid:x\u{0}",
		"fid:é",
		"ﬁd:x",
	] {
		assert!(!is_registrable_token(token), "{token:?}");
	}
}

#[test]
fn an_alarm_of_an_earlier_server_is_not_a_message_whatever_else_it_carries() {
	let alarm = |json: &str| {
		let start = json.find(r#""ts""#).unwrap();
		format!(r#"{{"type":"alarm",{}"#, &json[start..])
	};
	for known in [
		PUSH_JSON,
		&resync_json(),
		&proof_json(PROOF_CODE),
		r#"{"type":"reenroll","ts":1793000000}"#,
		r#"{"type":"reenroll","ts":1793000000,"reason":"policy:key"}"#,
	] {
		assert!(message(known).is_some(), "{known}");
		assert_eq!(message(&alarm(known)), None, "{known}");
	}
}

#[test]
fn a_reenroll_carries_only_its_timestamp() {
	let parsed = message(r#"{"type":"reenroll","ts":1793000000}"#);
	assert_eq!(parsed, Some(RelayMessage::Reenroll { ts: 1793000000 }));
	assert_eq!(parsed.map(|message| message.ts()), Some(1793000000));
}

#[test]
fn a_reenroll_ignores_unknown_fields() {
	let json = r#"{"type":"reenroll","ts":7,"reason":"upgrade","data":{"x":"y"},"fcmToken":"f:x"}"#;
	assert_eq!(message(json), Some(RelayMessage::Reenroll { ts: 7 }));
}

#[test]
fn a_reenroll_without_an_integer_timestamp_is_not_a_message() {
	for ts in [None, Some("1793000000.5"), Some(r#""1793000000""#)] {
		let field = ts.map_or(String::new(), |ts| format!(r#","ts":{ts}"#));
		let json = format!(r#"{{"type":"reenroll"{field}}}"#);
		assert_eq!(message(&json), None, "{ts:?}");
	}
}

#[test]
fn a_message_is_fresh_within_an_hour_either_way() {
	const NOW: i64 = 1793000000;
	for ts in [NOW, NOW - 3600, NOW + 3600] {
		assert!(is_fresh(ts, NOW), "{ts}");
	}
	for ts in [NOW - 3601, NOW + 3601] {
		assert!(!is_fresh(ts, NOW), "{ts}");
	}
}

#[test]
fn freshness_never_overflows_at_the_extremes() {
	assert!(!is_fresh(i64::MIN, i64::MAX));
	assert!(!is_fresh(i64::MAX, i64::MIN));
	assert!(!is_fresh(i64::MIN, 0));
	assert!(!is_fresh(0, i64::MAX));
	assert!(is_fresh(i64::MAX, i64::MAX));
	assert!(is_fresh(i64::MIN, i64::MIN));
	assert!(is_fresh(i64::MAX - 3600, i64::MAX));
	assert!(is_fresh(i64::MIN + 3600, i64::MIN));
}

const FORGOTTEN_DIGEST: &str = "ll2ijunEzfSAxbNZnb4FZ_E07QEObOVQ090M6HH_-CQ";

fn decoded(value: &str) -> Vec<u8> {
	URL_SAFE_NO_PAD.decode(value).unwrap()
}

fn forgotten_json(enrollment: &str) -> String {
	format!(
		r#"{{"type":"forgotten","ts":1793000000,"enrollment":{enrollment}}}"#
	)
}

fn forgotten_of(p256dh: &str, auth: &str) -> RelayMessage {
	message(&RelayMessage::forgotten_json(
		1793000000,
		&decoded(p256dh),
		&decoded(auth),
	))
	.unwrap()
}

#[test]
fn the_record_digest_is_sha_256_of_the_domain_the_p256dh_and_the_auth_secret() {
	assert_eq!(
		URL_SAFE_NO_PAD.encode(forgotten_enrollment(
			&decoded(P256DH),
			&decoded(AUTH_SECRET)
		)),
		FORGOTTEN_DIGEST
	);
}

#[test]
fn a_forgotten_message_carries_its_timestamp_and_the_digest_of_its_record() {
	let json = RelayMessage::forgotten_json(
		1793000000,
		&decoded(P256DH),
		&decoded(AUTH_SECRET),
	);
	assert_eq!(json, forgotten_json(&format!(r#""{FORGOTTEN_DIGEST}""#)));
	let parsed = message(&json).unwrap();
	assert_eq!(parsed.ts(), 1793000000);
	assert!(parsed.forgets(&decoded(P256DH), &decoded(AUTH_SECRET)));
}

#[test]
fn a_forgotten_message_forgets_no_other_record() {
	let parsed = forgotten_of(P256DH, AUTH_SECRET);
	assert!(!parsed.forgets(&decoded(OTHER_P256DH), &decoded(AUTH_SECRET)));
	assert!(!parsed.forgets(&decoded(P256DH), &[0; 16]));
	assert!(!parsed.forgets(&[], &[]));
	let reenroll = message(r#"{"type":"reenroll","ts":1793000000}"#).unwrap();
	assert!(!reenroll.forgets(&decoded(P256DH), &decoded(AUTH_SECRET)));
}

#[test]
fn the_record_digest_needs_the_domain_the_p256dh_and_the_auth_secret() {
	let p256dh = decoded(P256DH);
	let auth = decoded(AUTH_SECRET);
	let digest = forgotten_enrollment(&p256dh, &auth);
	assert_ne!(digest, sha256(&[p256dh.as_slice(), &auth].concat()));
	assert_ne!(digest, forgotten_enrollment(&p256dh, &[]));
	assert_ne!(digest, forgotten_enrollment(&[], &auth));
}

#[test]
fn a_forgotten_message_with_any_other_digest_is_not_a_message() {
	let standard = FORGOTTEN_DIGEST.replace('-', "+").replace('_', "/");
	let extra_bits = format!("{}R", &FORGOTTEN_DIGEST[..42]);
	for enrollment in [
		format!(r#""{FORGOTTEN_DIGEST}=""#),
		format!(r#""{standard}""#),
		format!(r#""{}""#, &FORGOTTEN_DIGEST[..42]),
		format!(r#""{FORGOTTEN_DIGEST}A""#),
		format!(r#""{extra_bits}""#),
		r#""""#.to_owned(),
		"null".to_owned(),
		"42".to_owned(),
		format!(r#"["{FORGOTTEN_DIGEST}"]"#),
	] {
		assert_eq!(message(&forgotten_json(&enrollment)), None, "{enrollment}");
	}
}

#[test]
fn a_forgotten_message_with_an_extra_or_missing_field_is_not_a_message() {
	for json in [
		format!(
			r#"{{"type":"forgotten","ts":1793000000,"enrollment":"{FORGOTTEN_DIGEST}","reason":"x"}}"#
		),
		format!(r#"{{"type":"forgotten","enrollment":"{FORGOTTEN_DIGEST}"}}"#),
		format!(
			r#"{{"type":"forgotten","ts":"1793000000","enrollment":"{FORGOTTEN_DIGEST}"}}"#
		),
		r#"{"type":"forgotten","ts":1793000000}"#.to_owned(),
	] {
		assert_eq!(message(&json), None, "{json}");
	}
}

#[test]
fn a_forgotten_message_more_than_an_hour_off_is_stale() {
	let parsed = forgotten_of(P256DH, AUTH_SECRET);
	assert!(is_fresh(parsed.ts(), parsed.ts() + 3600));
	assert!(!is_fresh(parsed.ts(), parsed.ts() + 3601));
	assert!(!is_fresh(parsed.ts(), parsed.ts() - 3601));
	assert!(!is_fresh(parsed.ts(), NOW + 86_400));
}

#[test]
fn a_forgotten_message_never_matches_keys_of_the_wrong_length() {
	let p256dh = decoded(P256DH);
	let auth = decoded(AUTH_SECRET);
	for (short_p256dh, short_auth) in [
		(&p256dh[..64], auth.as_slice()),
		(p256dh.as_slice(), &auth[..15]),
	] {
		let parsed = message(&RelayMessage::forgotten_json(
			1793000000,
			short_p256dh,
			short_auth,
		))
		.unwrap();
		assert!(!parsed.forgets(short_p256dh, short_auth));
	}
}
