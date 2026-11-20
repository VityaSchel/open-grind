use relay_protocol::{
	generate_keys, Credential, Enrollment, Ledger, PushKind, RelayCommitment,
	RelayKey, Store,
};

use super::*;
use crate::memory::{MemoryPreferences, MemoryVault};

const RELAY_KEY: &str = concat!(
	"04",
	"60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb6",
	"7903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299",
);
const NOW: i64 = 1_793_000_000;
const AUTH_SECRET: &str = "BTBZMqHH6r4Tts7J_aSIgg";

struct Shared {
	vault: MemoryVault,
	preferences: MemoryPreferences,
	sealing: [u8; 32],
}

impl Shared {
	fn new() -> Shared {
		Shared {
			vault: MemoryVault::default(),
			preferences: MemoryPreferences::default(),
			sealing: [7; 32],
		}
	}

	fn store(&self) -> GroupStore<&MemoryVault, &MemoryPreferences> {
		GroupStore::new(
			&self.vault,
			&self.preferences,
			SealingKey::from_bytes(&self.sealing).unwrap(),
		)
	}

	fn ledger(&self) -> Ledger<GroupStore<&MemoryVault, &MemoryPreferences>> {
		Ledger::new(self.store(), || NOW)
	}
}

fn commitment() -> RelayCommitment {
	RelayCommitment {
		instance: "relay-a".to_owned(),
		relay_key_hex: RELAY_KEY.to_owned(),
		profile_id: "1001".to_owned(),
		fcm_token: "fid:APA91bX".to_owned(),
		to: Some("5f2c9a0e".to_owned()),
		p256dh: "BCVxsr7N".to_owned(),
		credential: Credential::Auth(AUTH_SECRET.to_owned()),
		resync_ts: NOW,
	}
}

#[test]
fn a_committed_pairing_reads_back_whole_through_another_store_on_the_same_group(
) {
	let shared = Shared::new();
	shared.ledger().commit(&commitment());

	let extension = shared.ledger();
	assert!(extension.paired());
	assert_eq!(extension.instance().as_deref(), Some("relay-a"));
	assert_eq!(
		extension.relay_key(),
		Some(RelayKey::from_hex(RELAY_KEY).unwrap())
	);
	assert_eq!(extension.profile_id().as_deref(), Some("1001"));
	assert_eq!(extension.fcm_token().as_deref(), Some("fid:APA91bX"));
	assert_eq!(
		extension.enrollment(),
		Some(Enrollment {
			to: Some("5f2c9a0e".to_owned()),
			p256dh: "BCVxsr7N".to_owned(),
			credential: Credential::Auth(AUTH_SECRET.to_owned()),
		})
	);
}

#[test]
fn the_auth_secret_lives_sealed_in_the_vault_and_nowhere_in_the_suite() {
	let shared = Shared::new();
	shared.ledger().commit(&commitment());

	let sealed = shared.vault.item("auth").unwrap();
	assert!(!sealed
		.windows(AUTH_SECRET.len())
		.any(|window| window == AUTH_SECRET.as_bytes()));
	for key in shared.preferences.keys() {
		assert!(key.starts_with("push.ledger."), "{key}");
		assert_ne!(
			shared.preferences.text(&key).as_deref(),
			Some(AUTH_SECRET),
			"{key}"
		);
	}
	assert_eq!(
		shared.preferences.text("push.ledger.relay_key").as_deref(),
		Some(RELAY_KEY)
	);
	assert_eq!(
		shared.preferences.number("push.ledger.last_resync_ts"),
		Some(NOW)
	);
}

#[test]
fn the_seen_ring_one_process_writes_stops_a_repeat_in_the_other() {
	let shared = Shared::new();
	shared.ledger().commit(&commitment());

	assert!(!shared.ledger().seen_before("aa"));
	assert!(shared.ledger().seen_before("aa"));
	assert!(!shared.ledger().seen_before("bb"));
	assert_eq!(
		shared.preferences.text("push.ledger.seen").as_deref(),
		Some("aa,bb")
	);
}

#[test]
fn registered_tokens_round_trip_as_a_list() {
	let shared = Shared::new();
	let ledger = shared.ledger();
	ledger.commit(&commitment());
	ledger.record_registered("fid:APA91bX");

	assert_eq!(
		shared.preferences.list("push.ledger.registered"),
		Some(vec!["fid:APA91bX".to_owned()])
	);
	assert_eq!(
		shared.ledger().registered().into_iter().collect::<Vec<_>>(),
		["fid:APA91bX"]
	);
}

#[test]
fn forgetting_the_pairing_wipes_the_keys_and_the_ledger_but_keeps_the_settings()
{
	let shared = Shared::new();
	let store = shared.store();
	store.save_settings(&PushSettings {
		enabled: true,
		..PushSettings::default()
	});
	store
		.save_ua_keys(KeySlot::Committed, &generate_keys().unwrap())
		.unwrap();
	store
		.save_ua_keys(KeySlot::Setup, &generate_keys().unwrap())
		.unwrap();
	store.set_setup_relay_key(RelayKey::from_hex(RELAY_KEY).as_ref());
	let ledger = shared.ledger();
	ledger.commit(&commitment());
	ledger.record_deleted("fid:APA91bX");

	ledger.forget();

	assert!(shared.vault.accounts().is_empty());
	assert!(!ledger.paired());
	assert!(matches!(
		ledger.store().ua_keys(KeySlot::Committed),
		Ok(None)
	));
	assert_eq!(ledger.store().setup_relay_key(), None);
	assert!(shared
		.preferences
		.keys()
		.iter()
		.all(|key| !key.starts_with("push.ledger.")));
	assert!(shared.store().settings().enabled);
}

#[test]
fn a_key_slot_round_trips_its_private_key_and_auth() {
	let shared = Shared::new();
	let keys = generate_keys().unwrap();
	shared.store().save_ua_keys(KeySlot::Setup, &keys).unwrap();

	let loaded = shared.store().ua_keys(KeySlot::Setup).unwrap().unwrap();
	assert_eq!(loaded.private_key(), keys.private_key());
	assert_eq!(loaded.auth_secret(), keys.auth_secret());
	assert_eq!(loaded.p256dh(), keys.p256dh());
	assert!(matches!(
		shared.store().ua_keys(KeySlot::Committed),
		Ok(None)
	));
}

#[test]
fn promoting_the_setup_keys_commits_them_and_clears_the_setup() {
	let shared = Shared::new();
	let store = shared.store();
	let setup = generate_keys().unwrap();
	store
		.save_ua_keys(KeySlot::Committed, &generate_keys().unwrap())
		.unwrap();
	store.save_ua_keys(KeySlot::Setup, &setup).unwrap();
	store.set_setup_relay_key(RelayKey::from_hex(RELAY_KEY).as_ref());

	assert_eq!(store.promote_setup_keys(), Ok(true));

	let committed = store.ua_keys(KeySlot::Committed).unwrap().unwrap();
	assert_eq!(committed.p256dh(), setup.p256dh());
	assert!(matches!(store.ua_keys(KeySlot::Setup), Ok(None)));
	assert_eq!(store.setup_relay_key(), None);
	assert_eq!(store.promote_setup_keys(), Ok(false));
}

#[test]
fn a_locked_vault_is_unavailable_rather_than_empty() {
	let shared = Shared::new();
	shared
		.store()
		.save_ua_keys(KeySlot::Committed, &generate_keys().unwrap())
		.unwrap();
	shared.vault.lock();

	assert!(shared.store().ua_keys(KeySlot::Committed).is_err());
	assert!(shared
		.store()
		.save_ua_keys(KeySlot::Setup, &generate_keys().unwrap())
		.is_err());
}

#[test]
fn a_secret_sealed_by_another_install_reads_as_absent_yet_is_still_wiped() {
	let shared = Shared::new();
	shared
		.store()
		.save_ua_keys(KeySlot::Committed, &generate_keys().unwrap())
		.unwrap();
	let reinstalled = GroupStore::new(
		&shared.vault,
		&shared.preferences,
		SealingKey::from_bytes(&[9; 32]).unwrap(),
	);

	assert!(matches!(reinstalled.ua_keys(KeySlot::Committed), Ok(None)));
	assert!(reinstalled.keys().contains("ua_key"));
	Ledger::new(reinstalled, || NOW).forget();
	assert!(shared.vault.accounts().is_empty());
}

#[test]
fn settings_default_to_off_with_both_categories_and_round_trip() {
	let shared = Shared::new();
	assert_eq!(shared.store().settings(), PushSettings::default());

	let saved = PushSettings {
		enabled: true,
		messages: true,
		taps: false,
		language: Some("es-419".to_owned()),
	};
	shared.store().save_settings(&saved);
	assert_eq!(shared.store().settings(), saved);
	assert!(saved.shows(PushKind::Message));
	assert!(!saved.shows(PushKind::Tap));
	assert_eq!(shared.preferences.flag("push.category.taps"), Some(false));

	shared.store().save_settings(&PushSettings {
		language: None,
		..saved
	});
	assert_eq!(shared.preferences.text("push.language"), None);
}

#[test]
fn erasing_removes_every_push_value_and_secret_and_nothing_else() {
	let shared = Shared::new();
	shared
		.preferences
		.put("theme", Preference::Text("dark".to_owned()));
	shared.store().save_settings(&PushSettings::default());
	shared
		.store()
		.save_ua_keys(KeySlot::Committed, &generate_keys().unwrap())
		.unwrap();
	shared.ledger().commit(&commitment());

	shared.store().erase().unwrap();

	assert!(shared.vault.accounts().is_empty());
	assert_eq!(
		shared.preferences.keys().into_iter().collect::<Vec<_>>(),
		["theme"]
	);
}
