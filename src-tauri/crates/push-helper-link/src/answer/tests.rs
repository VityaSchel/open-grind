use relay_protocol::{Credential, Enrollment, Stop};
use serde_json::{json, Map, Value};

use super::{
	parse_answer, read_answer, Answer, AnswerMessage, Broken, BrokenCause,
	EnrollmentState, Paired,
};
use crate::error::{Field, LinkError};
use crate::json::canonical;
use crate::key::PairingKey;
use crate::seal::Nonce;
use crate::test_support::{
	account, answer_link, answer_members, key, raw_answer_link, relay_key,
	APP_KEY, FCM_TOKEN, P256DH, RELAY_KEY,
};

fn ready() -> Answer {
	Answer {
		counter: 1,
		account: account(),
		message: AnswerMessage::Paired(Paired {
			state: EnrollmentState::Ready,
			enrollment: Enrollment {
				to: None,
				p256dh: P256DH.to_owned(),
				credential: Credential::AppKey(APP_KEY.to_owned()),
			},
			relay_key: relay_key(),
			fcm_token: Some(FCM_TOKEN.to_owned()),
		}),
	}
}

fn broken() -> Answer {
	Answer {
		counter: 2,
		account: account(),
		message: AnswerMessage::Broken(Broken {
			cause: BrokenCause::Verification,
			code: "kms-key:user".to_owned(),
			ts: 1_795_000_000,
		}),
	}
}

fn parsed(members: &Map<String, Value>) -> Result<Answer, LinkError> {
	parse_answer(&canonical(&Value::Object(members.clone())))
}

fn edited(
	answer: &Answer,
	name: &str,
	value: Option<Value>,
) -> Result<Answer, LinkError> {
	let mut members = answer_members(answer);
	match value {
		Some(value) => members.insert(name.to_owned(), value),
		None => members.remove(name),
	};
	parsed(&members)
}

#[test]
fn a_paired_answer_opens_with_its_enrollment_relay_key_and_token() {
	let link = answer_link(&key(), &ready(), Nonce::Random);
	assert!(link.as_str().starts_with("opengrind://push-helper?v=1&m="));
	let opened = read_answer(link.as_str(), &[&key()]).unwrap();
	assert_eq!(opened.candidate, 0);
	assert_eq!(opened.answer, ready());
}

#[test]
fn a_paired_answer_without_a_token_is_still_a_pairing() {
	for token in [None, Some(Value::Null)] {
		let mut members = answer_members(&ready());
		members.insert("state".to_owned(), json!("registering"));
		match token {
			Some(token) => members.insert("fcmToken".to_owned(), token),
			None => members.remove("fcmToken"),
		};
		let AnswerMessage::Paired(paired) = parsed(&members).unwrap().message
		else {
			panic!("not a pairing");
		};
		assert_eq!(paired.state, EnrollmentState::Registering);
		assert_eq!(paired.fcm_token, None);
	}
	assert!(edited(&ready(), "fcmToken", None).is_ok());
}

#[test]
fn the_answer_opens_under_whichever_candidate_key_sealed_it() {
	let other = PairingKey::generate().unwrap();
	let link = answer_link(&key(), &broken(), Nonce::Random);
	let opened = read_answer(link.as_str(), &[&other, &key()]).unwrap();
	assert_eq!(opened.candidate, 1);
	assert_eq!(opened.answer, broken());
	assert_eq!(
		read_answer(link.as_str(), &[&other]),
		Err(LinkError::CannotOpen)
	);
	assert_eq!(read_answer(link.as_str(), &[]), Err(LinkError::CannotOpen));
}

#[test]
fn broken_refused_later_and_unpaired_answers_open_with_their_fields() {
	let verification = Answer {
		counter: 3,
		account: account(),
		message: AnswerMessage::Broken(Broken {
			cause: BrokenCause::Verification,
			code: "claim:debug-status".to_owned(),
			ts: 1,
		}),
	};
	let refused = Answer {
		counter: 4,
		account: account(),
		message: AnswerMessage::Refused,
	};
	let unpaired = Answer {
		counter: 5,
		account: account(),
		message: AnswerMessage::Unpaired,
	};
	let later = |retry_after_seconds| Answer {
		counter: 6,
		account: account(),
		message: AnswerMessage::Later {
			retry_after_seconds,
		},
	};
	for answer in [
		broken(),
		verification,
		refused,
		unpaired,
		later(None),
		later(Some(1)),
		later(Some(90)),
		later(Some(3_600)),
	] {
		let link = answer_link(&key(), &answer, Nonce::Random);
		assert_eq!(
			read_answer(link.as_str(), &[&key()]).unwrap().answer,
			answer
		);
	}
}

#[test]
fn a_broken_note_of_a_failed_check_stops_fast_mode_as_unverified() {
	let broken = Broken {
		cause: BrokenCause::Verification,
		code: "keys-binding".to_owned(),
		ts: 1,
	};
	assert_eq!(broken.stop(), Stop::Unverified);
	assert!(!broken.stop().prompts_update());
}

#[test]
fn a_damaged_ledger_keeps_its_own_stop() {
	let broken = Broken {
		cause: BrokenCause::Damaged,
		code: "open-grind:damaged".to_owned(),
		ts: 1,
	};
	assert_eq!(broken.stop(), Stop::Damaged);
}

#[test]
fn a_broken_answer_takes_any_timestamp_the_helper_recorded() {
	for ts in [0, -1, i64::MAX, i64::MIN] {
		assert!(edited(&broken(), "ts", Some(json!(ts))).is_ok(), "{ts}");
	}
}

#[test]
fn only_paired_broken_refused_later_and_unpaired_are_answers() {
	for kind in [
		"other", "Paired", "pair", "", "proof", "Unpaired", "unpair", "Later",
		"late",
	] {
		assert_eq!(
			edited(&ready(), "type", Some(json!(kind))),
			Err(LinkError::UnknownType),
			"{kind}"
		);
	}
	for kind in [
		None,
		Some(Value::Null),
		Some(json!(1)),
		Some(json!(["paired"])),
	] {
		assert_eq!(
			edited(&ready(), "type", kind),
			Err(LinkError::Field(Field::Type))
		);
	}
}

#[test]
fn an_answer_needs_a_positive_integer_counter() {
	for counter in [
		None,
		Some(json!(0)),
		Some(json!(-1)),
		Some(json!("1")),
		Some(json!(1.0)),
		Some(json!(1.5)),
		Some(json!(u64::MAX)),
		Some(Value::Null),
	] {
		assert_eq!(
			edited(&ready(), "n", counter.clone()),
			Err(LinkError::Counter),
			"{counter:?}"
		);
	}
	for raw in [
		r#"{"n":-0,"type":"refused","account":"AAECAwQFBgcICQoLDA0ODw"}"#,
		r#"{"n":1e0,"type":"refused","account":"AAECAwQFBgcICQoLDA0ODw"}"#,
		r#"{"n":9223372036854775808,"type":"refused","account":"AAECAwQFBgcICQoLDA0ODw"}"#,
	] {
		assert_eq!(
			parse_answer(raw.as_bytes()),
			Err(LinkError::Counter),
			"{raw}"
		);
	}
	assert!(parse_answer(
		br#"{"n":9223372036854775807,"type":"refused","account":"AAECAwQFBgcICQoLDA0ODw"}"#
	)
	.is_ok());
}

#[test]
fn an_answer_needs_a_well_formed_account_tag() {
	for tag in [
		None,
		Some(json!("short")),
		Some(json!("AAECAwQFBgcICQoLDA0ODx")),
		Some(json!(7)),
	] {
		assert_eq!(
			edited(&ready(), "account", tag),
			Err(LinkError::Field(Field::Account))
		);
	}
}

#[test]
fn a_pairing_with_any_malformed_field_is_refused() {
	let p256dh_bytes = crate::key::decode_base64url(P256DH).unwrap();
	let mut off_curve = p256dh_bytes.clone();
	off_curve[64] ^= 0x01;
	let off_curve = base64::Engine::encode(
		&base64::engine::general_purpose::URL_SAFE_NO_PAD,
		off_curve,
	);
	let mut compressed = p256dh_bytes.clone();
	compressed[0] = 0x02;
	let compressed = base64::Engine::encode(
		&base64::engine::general_purpose::URL_SAFE_NO_PAD,
		compressed,
	);
	let mut off_curve_relay_key = RELAY_KEY.to_owned();
	off_curve_relay_key.replace_range(128.., "00");
	let cases: Vec<(&str, Option<Value>, Field)> = vec![
		("state", None, Field::State),
		("state", Some(json!("Ready")), Field::State),
		("state", Some(json!("rejected")), Field::State),
		("p256dh", None, Field::P256dh),
		("p256dh", Some(json!(&P256DH[..86])), Field::P256dh),
		("p256dh", Some(json!(format!("{P256DH}A"))), Field::P256dh),
		("p256dh", Some(json!(off_curve)), Field::P256dh),
		("p256dh", Some(json!(compressed)), Field::P256dh),
		(
			"p256dh",
			Some(json!(P256DH.replace('_', "/"))),
			Field::P256dh,
		),
		("appKey", None, Field::AppKey),
		(
			"appKey",
			Some(json!("BTBZMqHH6r4Tts7J_aSIg")),
			Field::AppKey,
		),
		(
			"appKey",
			Some(json!("BTBZMqHH6r4Tts7J_aSIgh")),
			Field::AppKey,
		),
		(
			"appKey",
			Some(json!("BTBZMqHH6r4Tts7J_aSIgg==")),
			Field::AppKey,
		),
		("relayKey", None, Field::RelayKey),
		(
			"relayKey",
			Some(json!(RELAY_KEY.to_uppercase())),
			Field::RelayKey,
		),
		("relayKey", Some(json!(&RELAY_KEY[..128])), Field::RelayKey),
		(
			"relayKey",
			Some(json!(off_curve_relay_key)),
			Field::RelayKey,
		),
		("fcmToken", Some(json!("no-separator")), Field::FcmToken),
		("fcmToken", Some(json!(":token")), Field::FcmToken),
		("fcmToken", Some(json!("fid:")), Field::FcmToken),
		("fcmToken", Some(json!("fid:to ken")), Field::FcmToken),
		("fcmToken", Some(json!(1)), Field::FcmToken),
	];
	for (name, value, field) in cases {
		assert_eq!(
			edited(&ready(), name, value.clone()),
			Err(LinkError::Field(field)),
			"{name} {value:?}"
		);
	}
}

#[test]
fn a_broken_answer_needs_a_known_cause_a_well_formed_code_and_a_timestamp() {
	let cases: Vec<(&str, Option<Value>, Field)> = vec![
		("cause", None, Field::Cause),
		("cause", Some(json!("other")), Field::Cause),
		("cause", Some(json!("alarm")), Field::Cause),
		("cause", Some(json!("Alarm")), Field::Cause),
		("cause", Some(json!("damaged")), Field::Cause),
		("code", None, Field::Code),
		("code", Some(json!("")), Field::Code),
		("code", Some(json!("A")), Field::Code),
		("code", Some(json!("kms key")), Field::Code),
		("code", Some(json!("a".repeat(65))), Field::Code),
		("code", Some(json!("é")), Field::Code),
		("ts", None, Field::Ts),
		("ts", Some(json!("1")), Field::Ts),
		("ts", Some(json!(1.5)), Field::Ts),
		("ts", Some(json!(u64::MAX)), Field::Ts),
	];
	for (name, value, field) in cases {
		assert_eq!(
			edited(&broken(), name, value.clone()),
			Err(LinkError::Field(field)),
			"{name} {value:?}"
		);
	}
	assert!(edited(&broken(), "code", Some(json!("a".repeat(64)))).is_ok());
	assert!(edited(&broken(), "code", Some(json!("status-alarm"))).is_ok());
}

#[test]
fn a_later_answer_takes_only_a_whole_retry_delay_of_a_second_to_an_hour() {
	let later = Answer {
		counter: 1,
		account: account(),
		message: AnswerMessage::Later {
			retry_after_seconds: Some(60),
		},
	};
	for retry_after in [
		json!(0),
		json!(-1),
		json!(3_601),
		json!(86_400),
		json!(i64::MAX),
		json!(i64::MIN),
		json!(u64::MAX),
		json!(60.0),
		json!(1.5),
		json!("60"),
		json!(""),
		json!(true),
		json!([60]),
		json!({ "seconds": 60 }),
		Value::Null,
	] {
		assert_eq!(
			edited(&later, "retryAfter", Some(retry_after.clone())),
			Err(LinkError::Field(Field::RetryAfter)),
			"{retry_after}"
		);
	}
	for raw in ["-0", "6e1", "60.5", "9223372036854775808"] {
		let json = format!(
			r#"{{"n":1,"type":"later","account":"AAECAwQFBgcICQoLDA0ODw","retryAfter":{raw}}}"#
		);
		assert_eq!(
			parse_answer(json.as_bytes()),
			Err(LinkError::Field(Field::RetryAfter)),
			"{raw}"
		);
	}
	for seconds in [1, 60, 3_599, 3_600] {
		assert_eq!(
			edited(&later, "retryAfter", Some(json!(seconds)))
				.map(|answer| answer.message),
			Ok(AnswerMessage::Later {
				retry_after_seconds: Some(seconds),
			})
		);
	}
	assert_eq!(
		edited(&later, "retryAfter", None).map(|answer| answer.message),
		Ok(AnswerMessage::Later {
			retry_after_seconds: None,
		})
	);
}

#[test]
fn members_an_answer_does_not_use_are_ignored_but_a_repeated_one_is_refused() {
	assert_eq!(
		edited(&ready(), "future", Some(json!({"x": 1}))),
		Ok(ready())
	);
	let refused =
		r#"{"n":1,"type":"refused","account":"AAECAwQFBgcICQoLDA0ODw","n":2}"#;
	assert_eq!(parse_answer(refused.as_bytes()), Err(LinkError::Json));
	for raw in ["not json", "[]", "\"refused\""] {
		assert_eq!(parse_answer(raw.as_bytes()), Err(LinkError::Json), "{raw}");
	}
}

#[test]
fn an_answer_on_another_route_or_carrying_a_key_is_refused() {
	let link =
		crate::outbound::sealed_renew(&key(), 1, &account(), Nonce::Random)
			.unwrap();
	assert_eq!(read_answer(link.as_str(), &[&key()]), Err(LinkError::Route));
	let answer = answer_link(&key(), &ready(), Nonce::Random);
	let carrying = answer
		.as_str()
		.replace("?v=1&", &format!("?v=1&k={}&", key().base64url()));
	assert_eq!(
		read_answer(&carrying, &[&key()]),
		Err(LinkError::CarriedKey)
	);
}

#[test]
fn a_sealed_answer_that_is_not_json_is_refused_after_opening() {
	let link = raw_answer_link(&key(), "not json");
	assert_eq!(read_answer(&link, &[&key()]), Err(LinkError::Json));
}
