use relay_protocol::Credential;

use super::{
	confirm_body, enroll_body, fcm_token, lookup_body, record_body,
	registration, update_body, Confirm, Confirmation, Destination, Lookup,
	LookupApp, Record, Registration, Subscription, Update,
};
use crate::error::Transient;

const APNS_TOKEN: &str =
	"5f2c9a0e4b7d1c3e8a6f0b2d4c6e8a0f1b3d5f7a9c2e4a6c8e0b2d4f6a8c0e1d";
const ENDPOINT: &str = "https://ntfy.sh/upAbCdEf123456?up=1";
const P256DH: &str = "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
const AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";
const APP_KEY: &str = "q1Zk3sV0dW8yQm5hR2xpYQ";
const CODE: &str = "Zm9vYmFyYmF6cXV4cXV1dQ";
const FCM_TOKEN: &str = "fQ3x:APA91bH_token-value";

fn webpush() -> Subscription {
	Subscription {
		to: Destination::WebPush(ENDPOINT.to_owned()),
		p256dh: P256DH.to_owned(),
		auth: AUTH.to_owned(),
	}
}

fn apns() -> Subscription {
	Subscription {
		to: Destination::Apns(APNS_TOKEN.to_owned()),
		..webpush()
	}
}

fn text(body: Vec<u8>) -> String {
	String::from_utf8(body).unwrap()
}

#[test]
fn an_enroll_body_wraps_the_bare_destination_in_one_key() {
	assert_eq!(
		text(enroll_body(&webpush())),
		format!(
			r#"{{"to":{{"webpush":"{ENDPOINT}"}},"p256dh":"{P256DH}","auth":"{AUTH}"}}"#
		)
	);
	assert_eq!(
		text(enroll_body(&apns())),
		format!(
			r#"{{"to":{{"apns":"{APNS_TOKEN}"}},"p256dh":"{P256DH}","auth":"{AUTH}"}}"#
		)
	);
}

#[test]
fn a_confirm_body_adds_the_code_and_never_a_delegate_flag() {
	let body = text(confirm_body(&Confirm {
		subscription: &apns(),
		code: CODE,
	}));
	assert_eq!(
		body,
		format!(
			r#"{{"to":{{"apns":"{APNS_TOKEN}"}},"p256dh":"{P256DH}","auth":"{AUTH}","code":"{CODE}"}}"#
		)
	);
	assert!(!body.contains("delegate"));
}

#[test]
fn lookup_and_unenroll_bodies_carry_one_credential_and_no_destination() {
	let auth = Record {
		p256dh: P256DH.to_owned(),
		credential: Credential::Auth(AUTH.to_owned()),
	};
	let app_key = Record {
		p256dh: P256DH.to_owned(),
		credential: Credential::AppKey(APP_KEY.to_owned()),
	};
	assert_eq!(
		text(record_body(&auth)),
		format!(r#"{{"p256dh":"{P256DH}","auth":"{AUTH}"}}"#)
	);
	assert_eq!(
		text(record_body(&app_key)),
		format!(r#"{{"p256dh":"{P256DH}","appKey":"{APP_KEY}"}}"#)
	);
}

#[test]
fn only_the_helpers_lookup_names_its_app() {
	let lookup = |record, app| text(lookup_body(&Lookup { record, app }));
	let auth = Record {
		p256dh: P256DH.to_owned(),
		credential: Credential::Auth(AUTH.to_owned()),
	};
	let app_key = Record {
		p256dh: P256DH.to_owned(),
		credential: Credential::AppKey(APP_KEY.to_owned()),
	};
	for record in [&auth, &app_key] {
		assert_eq!(lookup(record, None), text(record_body(record)));
	}
	assert_eq!(
		lookup(&auth, Some(LookupApp::Helper)),
		format!(r#"{{"p256dh":"{P256DH}","auth":"{AUTH}","app":"helper"}}"#)
	);
	assert_eq!(
		lookup(&app_key, Some(LookupApp::Helper)),
		format!(
			r#"{{"p256dh":"{P256DH}","appKey":"{APP_KEY}","app":"helper"}}"#
		)
	);
}

#[test]
fn an_update_body_authenticates_the_current_record_and_names_the_new_one() {
	let current = apns();
	let new = Subscription {
		to: Destination::Apns("00ff".to_owned()),
		p256dh: "BNew".to_owned(),
		auth: "newAuth".to_owned(),
	};
	assert_eq!(
		text(update_body(&Update {
			current: &current,
			new: &new,
		})),
		format!(
			r#"{{"p256dh":"{P256DH}","auth":"{AUTH}","new":{{"to":{{"apns":"00ff"}},"p256dh":"BNew","auth":"newAuth"}}}}"#
		)
	);
}

#[test]
fn strings_are_escaped_as_json() {
	let tricky = Subscription {
		to: Destination::WebPush("https://up.example/a\"b\\c".to_owned()),
		..webpush()
	};
	assert!(text(enroll_body(&tricky))
		.starts_with(r#"{"to":{"webpush":"https://up.example/a\"b\\c"}"#));
}

#[test]
fn a_token_answer_needs_a_registrable_fcm_token() {
	assert_eq!(
		fcm_token(
			format!(r#"{{"fcmToken":"{FCM_TOKEN}","appKey":"x"}}"#).as_bytes()
		),
		Ok(FCM_TOKEN.to_owned())
	);
	for body in [
		"",
		"{}",
		r#"{"fcmToken":""}"#,
		r#"{"fcmToken":"has space"}"#,
	] {
		assert_eq!(
			fcm_token(body.as_bytes()),
			Err(Transient::MalformedResponse),
			"{body}"
		);
	}
}

#[test]
fn a_lookup_answer_names_its_state() {
	assert_eq!(
		registration(br#"{"state":"registering"}"#),
		Ok(Registration::Registering)
	);
	assert_eq!(
		registration(br#"{"state":"rejected"}"#),
		Ok(Registration::Rejected)
	);
	assert_eq!(
		registration(
			format!(r#"{{"state":"ready","fcmToken":"{FCM_TOKEN}"}}"#)
				.as_bytes()
		),
		Ok(Registration::Ready(FCM_TOKEN.to_owned()))
	);
	for body in [
		r#"{"state":"ready"}"#,
		r#"{"state":"ready","fcmToken":""}"#,
		r#"{"state":"paused"}"#,
		r#"{"fcmToken":"x"}"#,
		"<html>",
	] {
		assert_eq!(
			registration(body.as_bytes()),
			Err(Transient::MalformedResponse),
			"{body}"
		);
	}
}

#[test]
fn debug_output_never_shows_secrets_destinations_or_tokens() {
	let shown = [
		format!("{:?}", webpush()),
		format!("{:?}", apns()),
		format!(
			"{:?}",
			Record {
				p256dh: P256DH.to_owned(),
				credential: Credential::AppKey(APP_KEY.to_owned()),
			}
		),
		format!("{:?}", Confirmation::Token(FCM_TOKEN.to_owned())),
		format!("{:?}", Registration::Ready(FCM_TOKEN.to_owned())),
	];
	for shown in shown {
		for secret in [AUTH, APP_KEY, ENDPOINT, APNS_TOKEN, FCM_TOKEN, P256DH] {
			assert!(!shown.contains(secret), "{shown}");
		}
	}
	assert_eq!(format!("{:?}", webpush().to), "WebPush(..)");
}
