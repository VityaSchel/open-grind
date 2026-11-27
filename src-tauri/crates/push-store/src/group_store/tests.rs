use std::cell::RefCell;
use std::collections::BTreeMap;

use relay_protocol::{
	generate_keys, Credential, Enrollment, Ledger, PushKind, RelayCommitment,
	RelayKey, RelayRecord, Store, Unwritten,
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
const APP_KEY_SECRET: &str = "q83vEjRWeJCrze8SNFZ4kA";
const OLD_P256DH: &str = concat!(
	"BAIX5hfwtkQ5KCePlpmeaaI6TywVK99tbN9m5bgCgtTtGUp968uXcS0t2jyoWqh2",
	"Wlb0X8dYWZZS8ol8ZTBuV5Q",
);
const OLD_AUTH: &str = "IiIiIiIiIiIiIiIiIiIiIg";
const OLD_SEALED_AUTH: &str = concat!(
	"AeZQ4D909ykY_4DeDggGvub84X9M0TzlGP0-M0CpCnmesek7l50J_NiG1IikoJQU",
	"-_Pj",
);
const OLD_SEALED_UA_KEY: &str = concat!(
	"Ad-uwCuj4jIicl_QaezXLJCfHw_i8DiXHT41J7BSh91lgh5cS2QDQ7op-ZerYfJ4",
	"Gv3KdElrZbfhNQ_pwUSncsgeRteEEHHavMToDKVw00_oXdAL1cuQjGTrPQSp",
);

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

	fn written_before_app_keys() -> Shared {
		let shared = Shared::new();
		for (account, sealed) in
			[("auth", OLD_SEALED_AUTH), ("ua_key", OLD_SEALED_UA_KEY)]
		{
			let sealed = URL_SAFE_NO_PAD.decode(sealed).unwrap();
			shared.vault.write(account, &sealed).unwrap();
		}
		let text = |value: &str| Preference::Text(value.to_owned());
		for (key, value) in [
			("push.category.messages", Preference::Flag(true)),
			("push.category.taps", Preference::Flag(false)),
			("push.enabled", Preference::Flag(true)),
			("push.language", text("en")),
			("push.ledger.fcm_token", text("fid:APA91bX")),
			("push.ledger.instance", text("relay-a")),
			("push.ledger.last_resync_ts", Preference::Number(NOW)),
			("push.ledger.p256dh", text(OLD_P256DH)),
			("push.ledger.pending_delete", Preference::List(Vec::new())),
			("push.ledger.profile_id", text("1001")),
			(
				"push.ledger.registered",
				Preference::List(vec!["fid:APA91bX".to_owned()]),
			),
			("push.ledger.relay_key", text(RELAY_KEY)),
			("push.ledger.seen", text("aa")),
			("push.ledger.to", text("5f2c9a0e")),
		] {
			shared.preferences.put(key, value);
		}
		shared
	}

	fn contents(
		&self,
	) -> (BTreeMap<String, Vec<u8>>, BTreeMap<String, Preference>) {
		let sealed = self
			.vault
			.accounts()
			.into_iter()
			.map(|account| {
				let item = self.vault.item(&account).unwrap();
				(account, item)
			})
			.collect();
		let values = self
			.preferences
			.keys()
			.into_iter()
			.map(|key| {
				let value = self.preferences.value(&key).unwrap();
				(key, value)
			})
			.collect();
		(sealed, values)
	}
}

fn commitment() -> RelayCommitment {
	RelayCommitment {
		instance: "relay-a".to_owned(),
		relay_key_hex: RELAY_KEY.to_owned(),
		profile_id: "1001".to_owned(),
		fcm_token: Some("fid:APA91bX".to_owned()),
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
	shared.ledger().commit(&commitment()).unwrap();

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

fn held_by_app_key() -> RelayCommitment {
	RelayCommitment {
		to: None,
		credential: Credential::AppKey(APP_KEY_SECRET.to_owned()),
		..commitment()
	}
}

struct Sealed<'a> {
	account: &'a str,
	secret: &'a str,
}

fn assert_sealed(shared: &Shared, Sealed { account, secret }: Sealed<'_>) {
	let sealed = shared.vault.item(account).unwrap();
	assert!(!sealed
		.windows(secret.len())
		.any(|window| window == secret.as_bytes()));
	for key in shared.preferences.keys() {
		assert!(
			!shared
				.preferences
				.text(&key)
				.is_some_and(|text| text.contains(secret)),
			"{key}"
		);
	}
}

fn table(shared: &Shared) -> Table {
	Table::decode(&shared.preferences.text("push.ledger").unwrap()).unwrap()
}

#[test]
fn a_store_written_before_app_keys_reads_back_unchanged() {
	let shared = Shared::written_before_app_keys();
	let written = shared.contents();

	let ledger = shared.ledger();
	assert!(ledger.paired());
	assert_eq!(ledger.broken(), None);
	assert_eq!(ledger.instance().as_deref(), Some("relay-a"));
	assert_eq!(ledger.relay_key(), RelayKey::from_hex(RELAY_KEY));
	assert_eq!(ledger.profile_id().as_deref(), Some("1001"));
	assert_eq!(ledger.fcm_token().as_deref(), Some("fid:APA91bX"));
	assert_eq!(
		ledger.registered().into_iter().collect::<Vec<_>>(),
		["fid:APA91bX"]
	);
	assert!(ledger.pending_delete().is_empty());
	assert!(ledger.seen_before("aa").unwrap());
	assert_eq!(ledger.store().long("last_resync_ts"), Some(NOW));
	assert_eq!(
		ledger.enrollment(),
		Some(Enrollment {
			to: Some("5f2c9a0e".to_owned()),
			p256dh: OLD_P256DH.to_owned(),
			credential: Credential::Auth(OLD_AUTH.to_owned()),
		})
	);
	let keys = ledger.store().ua_keys(KeySlot::Committed).unwrap().unwrap();
	assert_eq!(keys.p256dh(), OLD_P256DH);
	assert_eq!(keys.auth(), OLD_AUTH);
	assert!(matches!(ledger.store().ua_keys(KeySlot::Setup), Ok(None)));
	assert_eq!(
		ledger.store().settings(),
		PushSettings {
			enabled: true,
			messages: true,
			taps: false,
			language: Some("en".to_owned()),
		}
	);

	assert!(!ledger.store().reenroll_requested());

	assert_eq!(shared.contents(), written);
}

#[test]
fn the_first_edit_moves_a_store_written_before_app_keys_into_one_table() {
	let shared = Shared::written_before_app_keys();
	let ledger = shared.ledger();

	assert!(!ledger.seen_before("bb").unwrap());

	assert_eq!(
		shared.preferences.keys().into_iter().collect::<Vec<_>>(),
		[
			"push.category.messages",
			"push.category.taps",
			"push.enabled",
			"push.language",
			"push.ledger",
		]
	);
	assert!(ledger.paired());
	assert_eq!(ledger.fcm_token().as_deref(), Some("fid:APA91bX"));
	assert!(ledger.seen_before("aa").unwrap());
	assert!(ledger.seen_before("bb").unwrap());
	assert_eq!(
		ledger.enrollment().unwrap().credential,
		Credential::Auth(OLD_AUTH.to_owned())
	);
	assert_eq!(
		ledger
			.store()
			.ua_keys(KeySlot::Committed)
			.unwrap()
			.unwrap()
			.p256dh(),
		OLD_P256DH
	);
	assert_eq!(
		shared.vault.accounts().into_iter().collect::<Vec<_>>(),
		["auth", "ua_key"]
	);
}

#[test]
fn a_pairing_held_by_app_key_reads_back_whole_without_a_destination() {
	let shared = Shared::new();
	shared.ledger().commit(&held_by_app_key()).unwrap();

	assert_eq!(
		shared.ledger().enrollment(),
		Some(Enrollment {
			to: None,
			p256dh: "BCVxsr7N".to_owned(),
			credential: Credential::AppKey(APP_KEY_SECRET.to_owned()),
		})
	);
	assert!(!shared.preferences.contains("push.ledger.to"));
	assert_sealed(
		&shared,
		Sealed {
			account: "app_key",
			secret: APP_KEY_SECRET,
		},
	);
}

#[test]
fn a_new_commitment_keeps_only_its_own_credential_in_the_vault() {
	let shared = Shared::new();
	let accounts = || shared.vault.accounts().into_iter().collect::<Vec<_>>();

	shared.ledger().commit(&commitment()).unwrap();
	assert_eq!(accounts(), ["auth"]);
	shared.ledger().commit(&held_by_app_key()).unwrap();
	assert_eq!(accounts(), ["app_key"]);
	shared.ledger().commit(&commitment()).unwrap();
	assert_eq!(accounts(), ["auth"]);

	assert_eq!(
		shared.ledger().enrollment().unwrap().credential,
		Credential::Auth(AUTH_SECRET.to_owned())
	);
}

#[test]
fn a_locked_vault_hides_the_app_key_and_forgetting_wipes_it() {
	let shared = Shared::new();
	shared.ledger().commit(&held_by_app_key()).unwrap();

	shared.vault.lock();
	assert_eq!(shared.ledger().enrollment(), None);
	shared.vault.unlock();
	assert!(shared.ledger().enrollment().is_some());

	shared.ledger().forget(None).unwrap();
	assert_eq!(
		shared.vault.accounts().into_iter().collect::<Vec<_>>(),
		["orphaned_records"]
	);
	assert_sealed(
		&shared,
		Sealed {
			account: "orphaned_records",
			secret: APP_KEY_SECRET,
		},
	);
}

#[test]
fn the_auth_secret_lives_sealed_in_the_vault_and_nowhere_in_the_suite() {
	let shared = Shared::new();
	shared.ledger().commit(&commitment()).unwrap();

	assert_sealed(
		&shared,
		Sealed {
			account: "auth",
			secret: AUTH_SECRET,
		},
	);
	assert_eq!(
		table(&shared).values.get("relay_key"),
		Some(&Preference::Text(RELAY_KEY.to_owned()))
	);
	assert_eq!(
		table(&shared).values.get("last_resync_ts"),
		Some(&Preference::Number(NOW))
	);
}

#[test]
fn the_seen_ring_one_process_writes_stops_a_repeat_in_the_other() {
	let shared = Shared::new();
	shared.ledger().commit(&commitment()).unwrap();

	assert!(!shared.ledger().seen_before("aa").unwrap());
	assert!(shared.ledger().seen_before("aa").unwrap());
	assert!(!shared.ledger().seen_before("bb").unwrap());
	assert_eq!(shared.store().string("seen").as_deref(), Some("aa,bb"));
}

#[test]
fn registered_tokens_round_trip_as_a_list() {
	let shared = Shared::new();
	let ledger = shared.ledger();
	ledger.commit(&commitment()).unwrap();
	ledger.record_registered("fid:APA91bX").unwrap();

	assert_eq!(
		table(&shared).values.get("registered"),
		Some(&Preference::List(vec!["fid:APA91bX".to_owned()]))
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
	store
		.set_setup_relay_key(RelayKey::from_hex(RELAY_KEY).as_ref())
		.unwrap();
	let ledger = shared.ledger();
	ledger.commit(&commitment()).unwrap();
	ledger.record_deleted("fid:APA91bX").unwrap();

	ledger.forget(None).unwrap();

	assert_eq!(
		shared.vault.accounts().into_iter().collect::<Vec<_>>(),
		["orphaned_records"]
	);
	assert!(!ledger.paired());
	assert!(matches!(
		ledger.store().ua_keys(KeySlot::Committed),
		Ok(None)
	));
	assert_eq!(ledger.store().setup_relay_key(), None);
	assert_eq!(
		shared.store().keys().into_iter().collect::<Vec<_>>(),
		["orphaned_records"]
	);
	assert_eq!(
		ledger.orphaned_records().into_iter().collect::<Vec<_>>(),
		[RelayRecord {
			p256dh: "BCVxsr7N".to_owned(),
			credential: Credential::Auth(AUTH_SECRET.to_owned()),
		}]
	);
	assert_sealed(
		&shared,
		Sealed {
			account: "orphaned_records",
			secret: AUTH_SECRET,
		},
	);
	assert!(shared.store().settings().enabled);
}

#[test]
fn an_edit_is_one_write_of_the_suite_whatever_it_seals() {
	let shared = Shared::new();
	shared.ledger().commit(&held_by_app_key()).unwrap();
	let writes = shared.preferences.writes();

	shared.ledger().commit(&commitment()).unwrap();

	assert_eq!(shared.preferences.writes() - writes, 1);
	assert_eq!(
		shared.ledger().enrollment().unwrap().credential,
		Credential::Auth(AUTH_SECRET.to_owned())
	);
}

#[test]
fn an_edit_the_vault_refuses_changes_nothing_at_all() {
	let shared = Shared::new();
	shared.ledger().commit(&held_by_app_key()).unwrap();
	let before = shared.contents();

	shared.vault.lock();
	assert_eq!(shared.ledger().commit(&commitment()), Err(Unwritten));
	shared.vault.unlock();

	assert_eq!(shared.contents(), before);
	let ledger = shared.ledger();
	assert_eq!(ledger.instance().as_deref(), Some("relay-a"));
	assert_eq!(
		ledger.enrollment().unwrap().credential,
		Credential::AppKey(APP_KEY_SECRET.to_owned())
	);
}

#[test]
fn an_edit_killed_before_the_suite_write_leaves_the_last_pairing_whole() {
	let shared = Shared::new();
	shared.ledger().commit(&commitment()).unwrap();
	let before = table(&shared);

	shared.preferences.kill_writes();
	let killed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
		shared
			.ledger()
			.commit(&RelayCommitment {
				instance: "relay-b".to_owned(),
				credential: Credential::Auth(
					"AAAAAAAAAAAAAAAAAAAAAA".to_owned(),
				),
				..commitment()
			})
			.unwrap();
	}));
	assert!(killed.is_err());
	shared.preferences.revive();

	assert_eq!(table(&shared), before);
	let ledger = shared.ledger();
	assert_eq!(ledger.instance().as_deref(), Some("relay-a"));
	assert_eq!(
		ledger.enrollment().unwrap().credential,
		Credential::Auth(AUTH_SECRET.to_owned())
	);

	ledger.commit(&held_by_app_key()).unwrap();
	assert_eq!(
		shared.vault.accounts().into_iter().collect::<Vec<_>>(),
		["app_key"]
	);
}

#[test]
fn a_secret_written_again_moves_to_the_other_slot_and_the_old_one_goes() {
	let shared = Shared::new();
	let ledger = shared.ledger();
	ledger.commit(&commitment()).unwrap();
	assert_eq!(table(&shared).sealed.get("auth"), Some(&Slot::Primary));

	ledger.commit(&commitment()).unwrap();
	assert_eq!(table(&shared).sealed.get("auth"), Some(&Slot::Alternate));
	assert_eq!(
		shared.vault.accounts().into_iter().collect::<Vec<_>>(),
		["auth.alternate"]
	);
	assert_eq!(
		shared.ledger().enrollment().unwrap().credential,
		Credential::Auth(AUTH_SECRET.to_owned())
	);
}

struct WatchedVault<'s> {
	vault: &'s MemoryVault,
	before_first_read: RefCell<Option<Box<dyn FnOnce() + 's>>>,
	reads: std::cell::Cell<usize>,
}

impl<'s> WatchedVault<'s> {
	fn new(
		vault: &'s MemoryVault,
		before_first_read: Option<Box<dyn FnOnce() + 's>>,
	) -> WatchedVault<'s> {
		WatchedVault {
			vault,
			before_first_read: RefCell::new(before_first_read),
			reads: std::cell::Cell::new(0),
		}
	}
}

impl Vault for WatchedVault<'_> {
	fn read(&self, account: &str) -> Result<Option<Vec<u8>>, Unavailable> {
		let before = self.before_first_read.borrow_mut().take();
		if let Some(before) = before {
			before();
		}
		self.reads.set(self.reads.get() + 1);
		self.vault.read(account)
	}

	fn write(&self, account: &str, secret: &[u8]) -> Result<(), Unavailable> {
		self.vault.write(account, secret)
	}

	fn delete(&self, account: &str) -> Result<(), Unavailable> {
		self.vault.delete(account)
	}
}

fn watched<'v, 's>(
	shared: &'v Shared,
	vault: &'v WatchedVault<'s>,
) -> GroupStore<&'v WatchedVault<'s>, &'v MemoryPreferences> {
	GroupStore::new(
		vault,
		&shared.preferences,
		SealingKey::from_bytes(&shared.sealing).unwrap(),
	)
}

fn put_auth(store: &impl Store, value: &str) {
	store
		.edit(vec![Edit::PutString {
			key: "auth".to_owned(),
			value: value.to_owned(),
		}])
		.unwrap();
}

#[test]
fn a_secret_moved_to_its_other_slot_after_the_table_was_read_is_found_on_one_retry(
) {
	let shared = Shared::new();
	put_auth(&shared.store(), "first");
	assert_eq!(table(&shared).sealed.get("auth"), Some(&Slot::Primary));
	let vault = WatchedVault::new(
		&shared.vault,
		Some(Box::new(|| put_auth(&shared.store(), "second"))),
	);
	let reader = watched(&shared, &vault);
	assert_eq!(reader.string("auth").as_deref(), Some("second"));
	assert_eq!(table(&shared).sealed.get("auth"), Some(&Slot::Alternate));
	assert_eq!(vault.reads.get(), 2);
}

#[test]
fn a_secret_whose_slot_is_really_gone_reads_as_missing_after_one_retry() {
	let shared = Shared::new();
	put_auth(&shared.store(), "first");
	shared.vault.delete(&Slot::Primary.account("auth")).unwrap();
	let vault = WatchedVault::new(&shared.vault, None);
	let reader = watched(&shared, &vault);
	assert_eq!(reader.string("auth"), None);
	assert_eq!(vault.reads.get(), 2);
}

#[test]
fn a_reenroll_request_waits_for_the_app_to_clear_it() {
	let shared = Shared::new();
	assert!(!shared.store().reenroll_requested());

	shared.store().set_reenroll_requested(true).unwrap();
	shared.store().set_reenroll_requested(true).unwrap();
	assert!(shared.store().reenroll_requested());

	shared.store().set_reenroll_requested(false).unwrap();
	assert!(!shared.store().reenroll_requested());
	assert!(shared.store().keys().is_empty());
}

#[test]
fn forgetting_the_pairing_drops_its_reenroll_request() {
	let shared = Shared::new();
	let ledger = shared.ledger();
	ledger.commit(&commitment()).unwrap();
	ledger.store().set_reenroll_requested(true).unwrap();

	ledger.forget(None).unwrap();

	assert!(!shared.store().reenroll_requested());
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
	store
		.set_setup_relay_key(RelayKey::from_hex(RELAY_KEY).as_ref())
		.unwrap();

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
	Ledger::new(reinstalled, || NOW).forget(None).unwrap();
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
	shared.ledger().commit(&commitment()).unwrap();
	shared.ledger().commit(&commitment()).unwrap();
	shared.store().set_reenroll_requested(true).unwrap();

	shared.store().erase().unwrap();

	assert!(shared.vault.accounts().is_empty());
	assert_eq!(
		shared.preferences.keys().into_iter().collect::<Vec<_>>(),
		["theme"]
	);
}

#[test]
fn forgetting_a_pairing_whose_record_cannot_be_sealed_still_forgets_it() {
	let shared = Shared::new();
	shared.ledger().commit(&commitment()).unwrap();

	shared.vault.refuse_writes();
	assert_eq!(shared.ledger().forget(None), Ok(true));

	let ledger = shared.ledger();
	assert!(!ledger.paired());
	assert_eq!(ledger.orphaned_records(), Default::default());
}

#[test]
fn forgetting_with_a_locked_vault_still_forgets_the_pairing() {
	let shared = Shared::new();
	shared.ledger().commit(&held_by_app_key()).unwrap();

	shared.vault.lock();
	assert_eq!(shared.ledger().forget(None), Ok(true));
	shared.vault.unlock();

	let ledger = shared.ledger();
	assert!(!ledger.paired());
	assert_eq!(ledger.enrollment(), None);
	assert_eq!(ledger.orphaned_records(), Default::default());
	assert_eq!(
		ledger.orphans().map(|orphans| orphans.tokens),
		Some(["fid:APA91bX".to_owned()].into())
	);
}
