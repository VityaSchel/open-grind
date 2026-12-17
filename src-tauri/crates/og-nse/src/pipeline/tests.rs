use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use base64::engine::general_purpose::{
	STANDARD as PADDED_STANDARD, URL_SAFE_NO_PAD,
};
use base64::Engine;
use push_store::memory::{MemoryPreferences, MemoryVault};
use push_store::{
	Group, GroupStore, KeySlot, PUSH_KEY_DIRECTORY, PUSH_KEY_FILE,
	PUSH_LEDGER_FILE,
};
use relay_protocol::fixtures::{
	padded, sealed_to, signed_by, PADDED_ENVELOPE_SIZE, REFERENCE_PUBLIC,
	REFERENCE_SCALAR,
};
use relay_protocol::{
	generate_keys, Credential, Ledger, RelayBreak, RelayCommitment, RelayKey,
	Stop, UaKeys,
};
use serde_json::{json, Value};

use super::*;

const NOW: i64 = 1_793_000_000;
const OTHER_SCALAR: &str =
	"0000000000000000000000000000000000000000000000000000000000000002";
const PROOF_CODE: &str = "q83vEjRWeJCrze8SNFZ4kA";
const SEALED_RECORD_SIZE: usize = 2919;
const ENCODED_RECORD_SIZE: usize = 3892;

struct ScratchDirectory(PathBuf);

impl ScratchDirectory {
	fn new() -> ScratchDirectory {
		static NEXT: AtomicU64 = AtomicU64::new(0);
		let path = std::env::temp_dir().join(format!(
			"og-nse-{}-{}",
			std::process::id(),
			NEXT.fetch_add(1, Ordering::Relaxed)
		));
		fs::create_dir_all(&path).unwrap();
		ScratchDirectory(path)
	}
}

impl Drop for ScratchDirectory {
	fn drop(&mut self) {
		fs::remove_dir_all(&self.0).ok();
	}
}

struct Phone {
	scratch: ScratchDirectory,
	vault: MemoryVault,
	preferences: MemoryPreferences,
	keys: UaKeys,
}

type Store<'a> = GroupStore<&'a MemoryVault, &'a MemoryPreferences>;

impl Phone {
	fn new() -> Phone {
		Phone {
			scratch: ScratchDirectory::new(),
			vault: MemoryVault::default(),
			preferences: MemoryPreferences::default(),
			keys: generate_keys().unwrap(),
		}
	}

	fn group(&self) -> Group<&MemoryVault, &MemoryPreferences> {
		Group {
			vault: &self.vault,
			preferences: &self.preferences,
			directory: self.scratch.0.join(PUSH_KEY_DIRECTORY),
		}
	}

	fn app(&self) -> Store<'_> {
		self.group().open_for_app().unwrap()
	}

	fn paired() -> Phone {
		let phone = Phone::new();
		let store = phone.app();
		store.save_ua_keys(KeySlot::Committed, &phone.keys).unwrap();
		store.save_settings(&PushSettings {
			enabled: true,
			..PushSettings::default()
		});
		phone.commit();
		phone
	}

	fn commit(&self) {
		self.ledger()
			.commit(&RelayCommitment {
				instance: "relay-a".to_owned(),
				relay_key_hex: REFERENCE_PUBLIC.to_owned(),
				profile_id: "222".to_owned(),
				fcm_token: Some("fid:APA91bX".to_owned()),
				to: Some("5f2c9a0e".to_owned()),
				p256dh: self.keys.p256dh(),
				credential: Credential::Auth(self.keys.auth()),
				resync_ts: NOW,
			})
			.unwrap();
	}

	fn in_setup() -> (Phone, UaKeys) {
		let phone = Phone::new();
		let setup = generate_keys().unwrap();
		let store = phone.app();
		store.save_ua_keys(KeySlot::Setup, &setup).unwrap();
		store
			.set_setup_relay_key(RelayKey::from_hex(REFERENCE_PUBLIC).as_ref())
			.unwrap();
		(phone, setup)
	}

	fn ledger(&self) -> Ledger<Store<'_>> {
		Ledger::new(self.app(), || NOW)
	}

	fn receive(&self, record: Option<&str>) -> Outcome {
		self.handle(record).outcome
	}

	fn handle(&self, record: Option<&str>) -> Handled {
		self.handle_at(Arrival {
			record,
			now_seconds: NOW,
		})
	}

	fn handle_at(
		&self,
		Arrival {
			record,
			now_seconds,
		}: Arrival<'_>,
	) -> Handled {
		receive(Delivery {
			record,
			group: self.group().open_for_extension(),
			now_seconds,
		})
	}
}

struct Arrival<'a> {
	record: Option<&'a str>,
	now_seconds: i64,
}

fn sealed(keys: &UaKeys, envelope: &[u8]) -> String {
	PADDED_STANDARD.encode(sealed_to(keys, &padded(envelope)))
}

fn signed(message: &Value) -> Vec<u8> {
	signed_by(message.to_string().as_bytes(), REFERENCE_SCALAR)
}

fn push(data: Value) -> Value {
	json!({"type": "push", "ts": NOW, "data": data})
}

fn message_data() -> Value {
	json!({
		"version": "2",
		"notificationId": "n-1",
		"channel": "id_grindr_notifications_channel_individual_v2",
		"action": "grindr://conversation?id=111%3A222&senderId=111",
		"title": "Viktor",
		"body": "hey",
		"senderId": "111",
		"timestamp": "1699999999000",
	})
}

fn with(mut data: Value, extra: Value) -> Value {
	let (Some(data_fields), Some(extra_fields)) =
		(data.as_object_mut(), extra.as_object())
	else {
		panic!("both are JSON objects");
	};
	for (key, value) in extra_fields {
		data_fields.insert(key.clone(), value.clone());
	}
	data
}

fn tap_data() -> Value {
	with(
		message_data(),
		json!({
			"notificationId": "poll:tap:222",
			"channel": "id_grindr_notifications_channel_tap_v2",
			"action": "grindr://taps-inbox",
			"body": "TAP_NOTIFICATION_BODY",
			"translateBody": "true",
			"translateTitle": "true",
			"title": "SOMEONE_TITLE",
		}),
	)
}

fn pushed(phone: &Phone, data: Value) -> String {
	sealed(&phone.keys, &signed(&push(data)))
}

#[test]
fn a_verified_message_shows_its_sender_and_text_in_its_conversation_thread() {
	let phone = Phone::paired();

	assert_eq!(
		phone.receive(Some(&pushed(&phone, message_data()))),
		Outcome::Show(Shown {
			kind: PushKind::Message,
			title: "Viktor".to_owned(),
			body: "hey".to_owned(),
			thread: "chat:111:222".to_owned(),
			notification_id: "n-1".to_owned(),
			sender_id: Some("111".to_owned()),
		})
	);
}

#[test]
fn a_verified_tap_shows_the_app_words_in_the_taps_thread() {
	let phone = Phone::paired();

	assert_eq!(
		phone.receive(Some(&pushed(&phone, tap_data()))),
		Outcome::Show(Shown {
			kind: PushKind::Tap,
			title: "Someone".to_owned(),
			body: "Tapped you".to_owned(),
			thread: "taps".to_owned(),
			notification_id: "poll:tap:222".to_owned(),
			sender_id: Some("111".to_owned()),
		})
	);
}

#[test]
fn a_media_message_reads_its_grindr_key_in_the_app_words() {
	let phone = Phone::paired();
	let data = with(
		message_data(),
		json!({"body": "CHAT_IMAGE_NOTIFICATION_BODY", "translateBody": "true"}),
	);

	let Outcome::Show(shown) = phone.receive(Some(&pushed(&phone, data)))
	else {
		panic!("the picture message was not shown");
	};
	assert_eq!(shown.body, "Sent you a picture");
}

#[test]
fn the_record_the_relay_pads_to_2816_bytes_fits_its_apns_budget_in_either_base64_alphabet(
) {
	let phone = Phone::paired();
	let record =
		sealed_to(&phone.keys, &padded(&signed(&push(message_data()))));
	assert_eq!(record.len(), SEALED_RECORD_SIZE);
	assert_eq!(padded(b"x").len(), PADDED_ENVELOPE_SIZE + 1);

	let standard = PADDED_STANDARD.encode(&record);
	assert_eq!(standard.len(), ENCODED_RECORD_SIZE);
	assert!(matches!(phone.receive(Some(&standard)), Outcome::Show(_)));
	let url_safe = sealed(
		&phone.keys,
		&signed(&push(with(
			message_data(),
			json!({"notificationId": "n-2"}),
		))),
	);
	let url_safe =
		URL_SAFE_NO_PAD.encode(PADDED_STANDARD.decode(url_safe).unwrap());
	assert!(matches!(phone.receive(Some(&url_safe)), Outcome::Show(_)));
}

#[test]
fn a_proof_for_the_setup_keys_the_app_expects_is_handed_over_quietly() {
	let (phone, setup) = Phone::in_setup();
	phone.app().expect_proof(&setup.p256dh()).unwrap();
	let proof = json!({"type": "proof", "ts": NOW, "code": PROOF_CODE});

	assert_eq!(
		phone.receive(Some(&sealed(&setup, &signed(&proof)))),
		Outcome::Quiet(Quiet::Proof)
	);
	assert_eq!(
		phone.app().take_proof(&setup.p256dh()).unwrap().as_deref(),
		Some(PROOF_CODE)
	);
}

#[test]
fn a_proof_nobody_expects_is_quiet_and_kept_nowhere() {
	let (phone, setup) = Phone::in_setup();
	let proof = json!({"type": "proof", "ts": NOW, "code": PROOF_CODE});

	assert_eq!(
		phone.receive(Some(&sealed(&setup, &signed(&proof)))),
		Outcome::Quiet(Quiet::Proof)
	);
	phone.app().expect_proof(&setup.p256dh()).unwrap();
	assert_eq!(phone.app().take_proof(&setup.p256dh()).unwrap(), None);
}

#[test]
fn a_proof_for_the_setup_keys_signed_by_another_key_is_unverified() {
	let (phone, setup) = Phone::in_setup();
	phone.app().expect_proof(&setup.p256dh()).unwrap();
	let proof = json!({"type": "proof", "ts": NOW, "code": PROOF_CODE});
	let forged = signed_by(proof.to_string().as_bytes(), OTHER_SCALAR);

	assert_eq!(
		phone.receive(Some(&sealed(&setup, &forged))),
		Outcome::Quiet(Quiet::Unverified)
	);
	assert_eq!(phone.app().take_proof(&setup.p256dh()).unwrap(), None);
}

#[test]
fn a_proof_for_the_committed_keys_is_ignored() {
	let phone = Phone::paired();
	phone.app().expect_proof(&phone.keys.p256dh()).unwrap();
	let proof = json!({"type": "proof", "ts": NOW, "code": PROOF_CODE});

	assert_eq!(
		phone.receive(Some(&sealed(&phone.keys, &signed(&proof)))),
		Outcome::Quiet(Quiet::Ignored)
	);
	assert_eq!(phone.app().take_proof(&phone.keys.p256dh()).unwrap(), None);
}

#[test]
fn unreadable_secrets_hand_back_the_original_passive_alert() {
	let phone = Phone::paired();
	let record = pushed(&phone, message_data());
	phone.vault.lock();

	assert_eq!(phone.receive(Some(&record)), Outcome::Original);
}

#[test]
fn an_unreadable_push_key_hands_back_the_original_passive_alert() {
	let phone = Phone::new();
	fs::create_dir_all(
		phone.scratch.0.join(PUSH_KEY_DIRECTORY).join(PUSH_KEY_FILE),
	)
	.unwrap();

	assert_eq!(phone.receive(Some("AAAA")), Outcome::Original);
}

#[test]
fn a_phone_the_app_never_set_up_is_quiet_and_unpaired() {
	let phone = Phone::new();
	assert_eq!(phone.receive(Some("AAAA")), Outcome::Quiet(Quiet::Unpaired));
	phone.app();
	assert_eq!(phone.receive(Some("AAAA")), Outcome::Quiet(Quiet::Unpaired));
}

#[test]
fn a_missing_or_garbled_record_is_quiet() {
	let phone = Phone::paired();
	for record in [None, Some("not base64!"), Some("")] {
		assert_eq!(
			phone.receive(record),
			Outcome::Quiet(Quiet::NoRecord),
			"{record:?}"
		);
	}
}

#[test]
fn a_record_for_other_keys_or_with_a_changed_byte_is_undecryptable() {
	let phone = Phone::paired();
	let other = generate_keys().unwrap();
	let envelope = signed(&push(message_data()));
	let mut changed = sealed_to(&phone.keys, &padded(&envelope));
	changed[100] ^= 1;

	for record in [
		sealed(&other, &envelope),
		PADDED_STANDARD.encode(&changed),
		PADDED_STANDARD.encode(b"short"),
	] {
		assert_eq!(
			phone.receive(Some(&record)),
			Outcome::Quiet(Quiet::Undecryptable)
		);
	}
}

#[test]
fn plaintext_that_is_no_signed_envelope_is_malformed() {
	let phone = Phone::paired();
	let not_json = signed_by(b"not json", REFERENCE_SCALAR);

	for envelope in [&b"tiny"[..], &not_json[..]] {
		assert_eq!(
			phone.receive(Some(&sealed(&phone.keys, envelope))),
			Outcome::Quiet(Quiet::Malformed)
		);
	}
}

#[test]
fn a_push_signed_by_any_key_but_the_pinned_one_is_unverified() {
	let phone = Phone::paired();
	let forged =
		signed_by(push(message_data()).to_string().as_bytes(), OTHER_SCALAR);

	assert_eq!(
		phone.receive(Some(&sealed(&phone.keys, &forged))),
		Outcome::Quiet(Quiet::Unverified)
	);
}

#[test]
fn keys_without_a_pinned_relay_key_verify_nothing() {
	let phone = Phone::new();
	phone
		.app()
		.save_ua_keys(KeySlot::Committed, &phone.keys)
		.unwrap();

	assert_eq!(
		phone.receive(Some(&pushed(&phone, message_data()))),
		Outcome::Quiet(Quiet::Unverified)
	);
}

#[test]
fn the_same_signed_push_twice_shows_once() {
	let phone = Phone::paired();
	let record = pushed(&phone, message_data());

	assert!(matches!(phone.receive(Some(&record)), Outcome::Show(_)));
	assert_eq!(
		phone.receive(Some(&record)),
		Outcome::Quiet(Quiet::Repeated)
	);
}

#[test]
fn a_resync_sent_as_an_alert_is_quiet_and_changes_no_token() {
	let phone = Phone::paired();
	let resync = json!({
		"type": "resync",
		"ts": NOW + 60,
		"fcmToken": "fid:APA91bNEW",
		"relayKey": REFERENCE_PUBLIC,
	});

	assert_eq!(
		phone.receive(Some(&sealed(&phone.keys, &signed(&resync)))),
		Outcome::Quiet(Quiet::Resync)
	);
	assert_eq!(phone.ledger().fcm_token().as_deref(), Some("fid:APA91bX"));
}

#[test]
fn a_damaged_ledger_file_quiets_every_message() {
	let phone = Phone::paired();
	fs::write(
		phone
			.scratch
			.0
			.join(PUSH_KEY_DIRECTORY)
			.join(PUSH_LEDGER_FILE),
		b"not a ledger",
	)
	.unwrap();

	assert!(phone.ledger().stopping());
	assert!(matches!(
		phone.receive(Some(&pushed(&phone, message_data()))),
		Outcome::Quiet(_)
	));
}

#[test]
fn an_alarm_of_an_earlier_server_is_a_message_of_unknown_type_and_changes_nothing(
) {
	let phone = Phone::paired();
	let ledger_file = phone
		.scratch
		.0
		.join(PUSH_KEY_DIRECTORY)
		.join(PUSH_LEDGER_FILE);
	let ledger_before = fs::read(&ledger_file).ok();
	let writes = phone.preferences.writes();
	let before = phone.ledger().enrollment();
	let alarm =
		json!({"type": "alarm", "ts": NOW - 30, "reason": "policy:key"});
	let record = sealed(&phone.keys, &signed(&alarm));

	for _ in 0..2 {
		assert_eq!(
			phone.receive(Some(&record)),
			Outcome::Quiet(Quiet::Malformed)
		);
	}
	assert_eq!(fs::read(&ledger_file).ok(), ledger_before);
	assert_eq!(phone.preferences.writes(), writes);
	let ledger = phone.ledger();
	assert!(!ledger.stopping());
	assert_eq!(ledger.unfinished_stop(), None);
	assert_eq!(ledger.broken(), None);
	assert_eq!(ledger.enrollment(), before);
	assert!(matches!(
		phone.receive(Some(&pushed(&phone, message_data()))),
		Outcome::Show(_)
	));
}

fn reenroll(ts: i64) -> Value {
	json!({"type": "reenroll", "ts": ts})
}

#[test]
fn a_reenroll_that_reaches_the_extension_is_ignored_and_changes_nothing() {
	let phone = Phone::paired();
	let before = phone.ledger().enrollment();
	let record = sealed(&phone.keys, &signed(&reenroll(NOW)));

	assert_eq!(phone.receive(Some(&record)), Outcome::Quiet(Quiet::Ignored));
	assert_eq!(
		phone.receive(Some(&record)),
		Outcome::Quiet(Quiet::Repeated)
	);

	let ledger = phone.ledger();
	assert!(ledger.paired());
	assert_eq!(ledger.broken(), None);
	assert_eq!(ledger.enrollment(), before);
	assert_eq!(ledger.fcm_token().as_deref(), Some("fid:APA91bX"));
	assert!(matches!(
		phone.receive(Some(&pushed(&phone, message_data()))),
		Outcome::Show(_)
	));
}

#[test]
fn a_reenroll_more_than_an_hour_from_the_phone_clock_is_stale() {
	for (ts, outcome) in [
		(NOW - 3601, Quiet::Stale),
		(NOW + 3601, Quiet::Stale),
		(i64::MIN, Quiet::Stale),
		(i64::MAX, Quiet::Stale),
		(NOW - 3600, Quiet::Ignored),
		(NOW + 3600, Quiet::Ignored),
	] {
		let phone = Phone::paired();

		assert_eq!(
			phone.receive(Some(&sealed(&phone.keys, &signed(&reenroll(ts))))),
			Outcome::Quiet(outcome),
			"{ts}"
		);
	}
}

#[test]
fn a_reenroll_signed_by_any_key_but_the_pinned_one_is_unverified() {
	let phone = Phone::paired();
	let forged = signed_by(reenroll(NOW).to_string().as_bytes(), OTHER_SCALAR);

	assert_eq!(
		phone.receive(Some(&sealed(&phone.keys, &forged))),
		Outcome::Quiet(Quiet::Unverified)
	);
}

#[test]
fn a_reenroll_without_a_whole_second_ts_is_malformed() {
	let phone = Phone::paired();
	for ts in [json!(null), json!("1793000000"), json!(1.5)] {
		let message = json!({"type": "reenroll", "ts": ts});

		assert_eq!(
			phone.receive(Some(&sealed(&phone.keys, &signed(&message)))),
			Outcome::Quiet(Quiet::Malformed),
			"{message}"
		);
	}
}

#[test]
fn a_push_to_a_broken_pairing_is_quiet() {
	let phone = Phone::paired();
	phone
		.ledger()
		.mark_broken(RelayBreak::AccountChanged, "relay-a", None)
		.unwrap();

	assert_eq!(
		phone.receive(Some(&pushed(&phone, message_data()))),
		Outcome::Quiet(Quiet::Broken)
	);
}

#[test]
fn a_push_to_the_setup_keys_is_quiet_until_they_are_committed() {
	let (phone, setup) = Phone::in_setup();

	assert_eq!(
		phone.receive(Some(&sealed(&setup, &signed(&push(message_data()))))),
		Outcome::Quiet(Quiet::Unpaired)
	);
}

#[test]
fn notifications_turned_off_or_a_category_turned_off_are_quiet() {
	let phone = Phone::paired();
	phone.app().save_settings(&PushSettings {
		enabled: true,
		taps: false,
		..PushSettings::default()
	});
	assert_eq!(
		phone.receive(Some(&pushed(&phone, tap_data()))),
		Outcome::Quiet(Quiet::Disabled)
	);
	assert!(matches!(
		phone.receive(Some(&pushed(&phone, message_data()))),
		Outcome::Show(_)
	));

	phone.app().save_settings(&PushSettings::default());
	let next = with(message_data(), json!({"notificationId": "n-2"}));
	assert_eq!(
		phone.receive(Some(&pushed(&phone, next))),
		Outcome::Quiet(Quiet::Disabled)
	);
}

#[test]
fn a_marketing_push_the_relay_forwarded_is_ignored_here() {
	let phone = Phone::paired();
	let campaign = with(message_data(), json!({"campaignId": "spring-sale"}));

	assert_eq!(
		phone.receive(Some(&pushed(&phone, campaign))),
		Outcome::Quiet(Quiet::Ignored)
	);
}

#[test]
fn clear_and_unsend_pushes_are_quiet_dismissals() {
	let phone = Phone::paired();
	let clear = json!({
		"version": "2",
		"notificationId": "poll:clear:111:222",
		"action": "grindr://clear?conversationId=111%3A222",
	});
	let unsend = json!({
		"version": "2",
		"notificationId": "u-1",
		"action": "grindr://unsend?notificationId=n-1",
	});
	let senders = json!({
		"version": "2",
		"notificationId": "poll:clear:senders",
		"action": "grindr://clear?profileIds=111,333",
	});

	assert_eq!(
		phone.receive(Some(&pushed(&phone, clear))),
		Outcome::Quiet(Quiet::Dismissed(Dismissal::Conversation(
			"111:222".to_owned()
		)))
	);
	assert_eq!(
		phone.receive(Some(&pushed(&phone, unsend))),
		Outcome::Quiet(Quiet::Dismissed(Dismissal::Notification(
			"n-1".to_owned()
		)))
	);
	assert_eq!(
		phone.receive(Some(&pushed(&phone, senders))),
		Outcome::Quiet(Quiet::Dismissed(Dismissal::Senders(vec![
			"111".to_owned(),
			"333".to_owned()
		])))
	);
}

#[test]
fn the_words_follow_the_language_the_app_saved() {
	let phone = Phone::paired();
	phone.app().save_settings(&PushSettings {
		enabled: true,
		language: Some("en".to_owned()),
		..PushSettings::default()
	});

	let handled = phone.handle(Some(&pushed(&phone, message_data())));
	assert_eq!(handled.words, Words::for_language(Some("en")));
	assert_eq!(handled.words.fallback(), "New notification");
}

#[test]
fn a_dismissal_covers_only_the_notifications_it_names() {
	let conversation = Dismissal::Conversation("111:222".to_owned());
	let senders = Dismissal::Senders(vec!["111".to_owned()]);
	let notification = Dismissal::Notification("n-1".to_owned());
	let message = Delivered {
		thread: "chat:111:222",
		sender_id: Some("111"),
		notification_id: Some("n-1"),
	};
	let other = Delivered {
		thread: "chat:111:2222",
		sender_id: Some("1111"),
		notification_id: Some("n-11"),
	};
	let housekeeping = Delivered {
		thread: "og.housekeeping",
		sender_id: None,
		notification_id: None,
	};

	for dismissal in [&conversation, &senders, &notification] {
		assert!(dismissal.covers(&message), "{dismissal:?}");
		assert!(!dismissal.covers(&other), "{dismissal:?}");
		assert!(!dismissal.covers(&housekeeping), "{dismissal:?}");
	}
}

#[test]
fn every_run_removes_older_placeholders_and_what_a_dismissal_covers() {
	let delivered = [
		DeliveredNotification {
			identifier: "placeholder-1",
			delivered: Delivered {
				thread: HOUSEKEEPING_THREAD,
				sender_id: None,
				notification_id: None,
			},
		},
		DeliveredNotification {
			identifier: "message",
			delivered: Delivered {
				thread: "chat:111:222",
				sender_id: Some("111"),
				notification_id: Some("n-1"),
			},
		},
		DeliveredNotification {
			identifier: "tap",
			delivered: Delivered {
				thread: "taps",
				sender_id: Some("333"),
				notification_id: Some("n-2"),
			},
		},
		DeliveredNotification {
			identifier: "placeholder-2",
			delivered: Delivered {
				thread: HOUSEKEEPING_THREAD,
				sender_id: None,
				notification_id: None,
			},
		},
	];

	assert_eq!(
		to_remove(&delivered, None),
		vec!["placeholder-1", "placeholder-2"]
	);
	assert_eq!(
		to_remove(
			&delivered,
			Some(&Dismissal::Conversation("111:222".to_owned()))
		),
		vec!["placeholder-1", "message", "placeholder-2"]
	);
	assert!(to_remove(&delivered[1..3], None).is_empty());
}

#[test]
fn an_unfinished_stop_quiets_every_message_until_the_app_finishes_it() {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let phone = Phone::paired();
		phone.ledger().begin_stop(stop).unwrap();

		for message in [
			push(message_data()),
			reenroll(NOW),
			json!({"type": "proof", "ts": NOW, "code": PROOF_CODE}),
		] {
			assert_eq!(
				phone.receive(Some(&sealed(&phone.keys, &signed(&message)))),
				Outcome::Quiet(Quiet::Stopping),
				"{stop:?} {message}"
			);
		}

		phone.ledger().end_stop().unwrap();
		assert!(
			matches!(
				phone.receive(Some(&pushed(&phone, message_data()))),
				Outcome::Show(_)
			),
			"{stop:?}"
		);
	}
}

#[test]
fn a_forgotten_message_is_ignored_quietly_and_writes_nothing() {
	let phone = Phone::paired();
	let ledger_file = phone
		.scratch
		.0
		.join(PUSH_KEY_DIRECTORY)
		.join(PUSH_LEDGER_FILE);
	let ledger_before = fs::read(&ledger_file).ok();
	let writes = phone.preferences.writes();
	let forgotten: Value = serde_json::from_str(&RelayMessage::forgotten_json(
		NOW - 30,
		b"p256dh",
		b"auth",
	))
	.unwrap();

	assert_eq!(
		phone.receive(Some(&sealed(&phone.keys, &signed(&forgotten)))),
		Outcome::Quiet(Quiet::Ignored)
	);
	assert_eq!(fs::read(&ledger_file).ok(), ledger_before);
	assert_eq!(phone.preferences.writes(), writes);
	assert!(!phone.ledger().stopping());
	assert_eq!(phone.ledger().broken(), None);
}
