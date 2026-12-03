use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;

use relay_protocol::{
	generate_keys, Committing, Credential, Edit, Enrollment, KillSwitch,
	Ledger, PushKind, RelayCommitment, RelayKey, RelayRecord, Shutdown, Stop,
	StopRetry, Store, Unwritten,
};

use super::*;
use crate::group::{PUSH_LEDGER_DAMAGED, PUSH_LEDGER_FILE};
use crate::memory::{MemoryPreferences, MemoryVault};
use crate::scratch::Scratch;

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

type Contents = (
	BTreeMap<String, Vec<u8>>,
	BTreeMap<String, Preference>,
	Option<Vec<u8>>,
);

struct Shared {
	vault: MemoryVault,
	preferences: MemoryPreferences,
	sealing: [u8; 32],
	scratch: Scratch,
}

impl Shared {
	fn new() -> Shared {
		Shared {
			vault: MemoryVault::default(),
			preferences: MemoryPreferences::default(),
			sealing: [7; 32],
			scratch: Scratch::new(),
		}
	}

	fn store(&self) -> GroupStore<&MemoryVault, &MemoryPreferences> {
		GroupStore::new(
			&self.vault,
			&self.preferences,
			SealingKey::from_bytes(&self.sealing).unwrap(),
			GroupFile::new(self.scratch.path().to_owned()),
		)
	}

	fn table_file(&self) -> Option<Vec<u8>> {
		fs::read(self.scratch.path().join(PUSH_LEDGER_FILE)).ok()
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

	fn contents(&self) -> Contents {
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
		(sealed, values, self.table_file())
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
	Table::decode(&String::from_utf8(shared.table_file().unwrap()).unwrap())
		.unwrap()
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
		]
	);
	assert!(table(&shared).values.contains_key("instance"));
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
	assert!(!table(&shared).values.contains_key("to"));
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
fn an_edit_replaces_the_ledger_file_whole_whatever_it_seals() {
	let shared = Shared::new();
	shared.ledger().commit(&held_by_app_key()).unwrap();
	let writes = shared.preferences.writes();

	shared.ledger().commit(&commitment()).unwrap();

	assert_eq!(shared.preferences.writes(), writes);
	assert_eq!(
		fs::read_dir(shared.scratch.path())
			.unwrap()
			.map(|entry| entry.unwrap().file_name().into_string().unwrap())
			.collect::<BTreeSet<_>>(),
		BTreeSet::from(["push.ledger".to_owned(), "push.lock".to_owned()])
	);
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
fn an_edit_whose_ledger_file_cannot_be_replaced_leaves_the_last_pairing_whole()
{
	let shared = Shared::new();
	shared.ledger().commit(&commitment()).unwrap();
	let before = shared.contents();
	let blocker = shared.scratch.path().join("push.ledger.tmp");
	fs::create_dir(&blocker).unwrap();

	assert_eq!(
		shared.ledger().commit(&RelayCommitment {
			instance: "relay-b".to_owned(),
			credential: Credential::Auth("AAAAAAAAAAAAAAAAAAAAAA".to_owned()),
			..commitment()
		}),
		Err(Unwritten)
	);
	assert_eq!(
		shared.ledger().store().edit(vec![Edit::PutLong {
			key: "stop_retry_due".to_owned(),
			value: NOW,
		}]),
		Err(Unwritten)
	);
	assert_eq!(shared.ledger().forget(None), Err(Unwritten));
	fs::remove_dir(&blocker).unwrap();

	assert_eq!(shared.contents(), before);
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
		GroupFile::new(shared.scratch.path().to_owned()),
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
fn a_proof_is_kept_only_for_the_keys_the_app_expects_and_taken_once() {
	let shared = Shared::new();
	let proof = Proof {
		p256dh: OLD_P256DH,
		code: APP_KEY_SECRET,
	};
	assert!(!shared.store().store_proof(proof).unwrap());
	assert!(shared.store().keys().is_empty());

	shared.store().expect_proof(OLD_P256DH).unwrap();
	let other = Proof {
		p256dh: "other",
		code: AUTH_SECRET,
	};
	assert!(!shared.store().store_proof(other).unwrap());
	assert_eq!(shared.store().take_proof(OLD_P256DH).unwrap(), None);

	assert!(shared.store().store_proof(proof).unwrap());
	assert_eq!(shared.store().take_proof("other").unwrap(), None);
	assert_eq!(
		shared.store().take_proof(OLD_P256DH).unwrap().as_deref(),
		Some(APP_KEY_SECRET)
	);
	assert_eq!(shared.store().take_proof(OLD_P256DH).unwrap(), None);
}

#[test]
fn expecting_new_keys_or_nothing_drops_a_proof_not_yet_taken() {
	let shared = Shared::new();
	let proof = Proof {
		p256dh: OLD_P256DH,
		code: APP_KEY_SECRET,
	};
	shared.store().expect_proof(OLD_P256DH).unwrap();
	shared.store().store_proof(proof).unwrap();
	shared.store().expect_proof(OLD_P256DH).unwrap();
	assert_eq!(shared.store().take_proof(OLD_P256DH).unwrap(), None);

	shared.store().store_proof(proof).unwrap();
	shared.store().stop_expecting_proof().unwrap();
	assert_eq!(shared.store().take_proof(OLD_P256DH).unwrap(), None);
	assert!(shared.store().keys().is_empty());
}

#[test]
fn a_setup_begins_with_its_keys_relay_key_and_expected_proof_in_one_write() {
	let shared = Shared::new();
	let keys = generate_keys().unwrap();
	let relay_key = RelayKey::from_hex(RELAY_KEY).unwrap();
	let store = shared.store();
	store
		.begin_setup(Setup {
			keys: &keys,
			relay_key: &relay_key,
		})
		.unwrap();

	let setup = store.ua_keys(KeySlot::Setup).unwrap().unwrap();
	assert_eq!(setup.p256dh(), keys.p256dh());
	assert_eq!(setup.auth(), keys.auth());
	assert!(store.setup_relay_key() == Some(relay_key));
	let code = Proof {
		p256dh: &keys.p256dh(),
		code: APP_KEY_SECRET,
	};
	assert!(store.store_proof(code).unwrap());

	store.abandon_setup().unwrap();
	assert!(matches!(store.ua_keys(KeySlot::Setup), Ok(None)));
	assert!(store.setup_relay_key().is_none());
	assert_eq!(store.take_proof(&keys.p256dh()).unwrap(), None);
	assert!(shared.vault.accounts().is_empty());
}

#[test]
fn a_commit_handed_the_promotion_moves_the_setup_keys_in_with_the_pairing() {
	let shared = Shared::new();
	let keys = generate_keys().unwrap();
	let relay_key = RelayKey::from_hex(RELAY_KEY).unwrap();
	let ledger = shared.ledger();
	ledger
		.store()
		.begin_setup(Setup {
			keys: &keys,
			relay_key: &relay_key,
		})
		.unwrap();
	let promotion = ledger.store().promotion().unwrap().unwrap();

	ledger
		.commit_with(Committing {
			commitment: &commitment(),
			also: promotion,
		})
		.unwrap();

	let store = shared.store();
	let committed = store.ua_keys(KeySlot::Committed).unwrap().unwrap();
	assert_eq!(committed.p256dh(), keys.p256dh());
	assert_eq!(committed.auth(), keys.auth());
	assert!(matches!(store.ua_keys(KeySlot::Setup), Ok(None)));
	assert!(store.setup_relay_key().is_none());
	assert_eq!(store.take_proof(&keys.p256dh()).unwrap(), None);
	assert!(shared.ledger().paired());
}

#[test]
fn there_is_nothing_to_promote_without_setup_keys() {
	let shared = Shared::new();
	assert!(shared.store().promotion().unwrap().is_none());
}

#[test]
fn forgetting_the_pairing_drops_an_expected_proof() {
	let shared = Shared::new();
	let ledger = shared.ledger();
	ledger.commit(&commitment()).unwrap();
	ledger.store().expect_proof(OLD_P256DH).unwrap();
	ledger
		.store()
		.store_proof(Proof {
			p256dh: OLD_P256DH,
			code: APP_KEY_SECRET,
		})
		.unwrap();

	ledger.forget(None).unwrap();

	assert_eq!(shared.store().take_proof(OLD_P256DH).unwrap(), None);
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
		GroupFile::new(shared.scratch.path().to_owned()),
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
	shared.store().expect_proof(OLD_P256DH).unwrap();

	shared.store().erase().unwrap();

	assert!(shared.vault.accounts().is_empty());
	assert_eq!(
		shared.preferences.keys().into_iter().collect::<Vec<_>>(),
		["theme"]
	);
	assert_eq!(shared.table_file(), None);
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

struct Failed;

impl From<Unwritten> for Failed {
	fn from(_: Unwritten) -> Failed {
		Failed
	}
}

#[derive(Default)]
struct Effects {
	done: RefCell<Vec<&'static str>>,
	retries: RefCell<Vec<Option<Stop>>>,
}

impl Effects {
	fn done(&self) -> Vec<&'static str> {
		self.done.borrow().clone()
	}

	fn effect(&self, name: &'static str) -> Result<(), Failed> {
		self.done.borrow_mut().push(name);
		Ok(())
	}
}

impl Shutdown for Effects {
	type Failure = Failed;

	fn abort_setup(&self) -> Result<(), Failed> {
		self.effect("abort setup")
	}

	fn cancel_jobs(&self) -> Result<(), Failed> {
		self.effect("cancel jobs")
	}

	fn unregister_distributor(&self, _instance: &str) -> Result<(), Failed> {
		self.effect("unregister distributor")
	}

	fn schedule_orphan_cleanup(&self) -> Result<(), Failed> {
		self.effect("schedule orphan cleanup")
	}

	fn leave_relay(&self) -> Result<(), Failed> {
		self.effect("leave relay")
	}

	fn delete_orphans_promptly(&self) -> Result<(), Failed> {
		self.effect("delete orphans promptly")
	}

	fn schedule_stop_retry(&self, retry: StopRetry<Failed>) {
		self.retries.borrow_mut().push(retry.stop);
	}
}

#[test]
fn a_damaged_ledger_file_is_set_aside_and_stops_fast_mode_once_until_it_is_set_up_again(
) {
	let shared = Shared::new();
	shared.ledger().commit(&commitment()).unwrap();
	let path = shared.scratch.path().join(PUSH_LEDGER_FILE);
	fs::write(&path, b"{\"values\":").unwrap();

	let ledger = shared.ledger();
	assert!(ledger.store().damaged());
	assert!(ledger.stopping());
	assert!(!ledger.paired());

	let effects = Effects::default();
	let kill_switch = KillSwitch::isolated(&ledger, &effects);
	assert!(kill_switch.settled());
	assert_eq!(
		fs::read(shared.scratch.path().join(PUSH_LEDGER_DAMAGED)).unwrap(),
		b"{\"values\":"
	);
	assert!(!ledger.store().damaged());
	assert!(!ledger.stopping());
	assert!(ledger.store().contains("unenrolls_barred"));
	assert!(shared.vault.accounts().is_empty());
	assert_eq!(
		effects.done(),
		["abort setup", "cancel jobs", "leave relay"]
	);
	assert!(kill_switch.settled());
	assert_eq!(
		effects.done(),
		["abort setup", "cancel jobs", "leave relay"]
	);
	assert!(effects.retries.borrow().is_empty());
	assert_eq!(ledger.take_stop().unwrap(), Some(Stop::Damaged));

	ledger.commit(&commitment()).unwrap();
	assert!(ledger.paired());
	assert!(!ledger.store().contains("unenrolls_barred"));
}

#[test]
fn a_repair_whose_write_fails_keeps_the_damaged_ledger_and_is_tried_again() {
	let shared = Shared::new();
	shared.ledger().commit(&commitment()).unwrap();
	let path = shared.scratch.path().join(PUSH_LEDGER_FILE);
	fs::write(&path, b"{\"values\":").unwrap();
	let blocker = shared.scratch.path().join("push.ledger.tmp");
	fs::create_dir(&blocker).unwrap();

	let ledger = shared.ledger();
	let effects = Effects::default();
	let kill_switch = KillSwitch::isolated(&ledger, &effects);
	assert!(!kill_switch.settled());
	assert_eq!(fs::read(&path).unwrap(), b"{\"values\":");
	assert!(ledger.stopping());
	assert_eq!(*effects.retries.borrow(), [None]);
	assert!(effects.done().is_empty());

	fs::remove_dir(&blocker).unwrap();
	assert!(kill_switch.settled());
	assert_eq!(ledger.take_stop().unwrap(), Some(Stop::Damaged));
	assert!(shared.vault.accounts().is_empty());
}

#[test]
fn a_downgrade_repair_whose_write_fails_keeps_the_defaults_and_stays_stopped() {
	let shared = Shared::written_before_app_keys();
	assert!(!shared.ledger().seen_before("bb").unwrap());
	shared.preferences.put(
		"push.ledger.instance",
		Preference::Text("relay-b".to_owned()),
	);
	let blocker = shared.scratch.path().join("push.ledger.tmp");
	fs::create_dir(&blocker).unwrap();

	let ledger = shared.ledger();
	let effects = Effects::default();
	assert!(!KillSwitch::isolated(&ledger, &effects).settled());
	assert!(shared.preferences.contains("push.ledger.instance"));
	assert!(ledger.stopping());
	assert!(!ledger.paired());

	fs::remove_dir(&blocker).unwrap();
	assert!(KillSwitch::isolated(&ledger, &effects).settled());
	assert!(!shared.preferences.contains("push.ledger.instance"));
	assert_eq!(ledger.take_stop().unwrap(), Some(Stop::Damaged));
}

#[test]
fn an_unreadable_ledger_file_refuses_every_write_and_asks_for_the_stop_to_be_retried(
) {
	let shared = Shared::new();
	shared.ledger().commit(&commitment()).unwrap();
	let path = shared.scratch.path().join(PUSH_LEDGER_FILE);
	fs::remove_file(&path).unwrap();
	fs::create_dir(&path).unwrap();

	let ledger = shared.ledger();
	assert!(ledger.stopping());
	assert_eq!(ledger.seen_before("aa"), Err(Unwritten));
	assert_eq!(ledger.commit(&commitment()), Err(Unwritten));
	let effects = Effects::default();
	let kill_switch = KillSwitch::isolated(&ledger, &effects);
	assert!(!kill_switch.settled());
	assert_eq!(*effects.retries.borrow(), [None]);
	assert!(effects.done().is_empty());
	assert!(!shared.scratch.path().join(PUSH_LEDGER_DAMAGED).exists());
	assert!(path.is_dir());

	fs::remove_dir(&path).unwrap();
	assert!(kill_switch.settled());
}

#[test]
fn a_ledger_file_this_process_cannot_read_stays_shut_and_is_never_taken_for_damage(
) {
	let shared = Shared::new();
	shared.ledger().commit(&commitment()).unwrap();
	let path = shared.scratch.path().join(PUSH_LEDGER_FILE);
	let aside = shared.scratch.path().join("ledger-aside");
	let before = fs::read(&path).unwrap();
	fs::rename(&path, &aside).unwrap();
	std::os::unix::fs::symlink(&path, &path).unwrap();

	let ledger = shared.ledger();
	assert!(ledger.stopping());
	assert_eq!(ledger.commit(&commitment()), Err(Unwritten));
	let effects = Effects::default();
	assert!(!KillSwitch::isolated(&ledger, &effects).settled());
	assert_eq!(*effects.retries.borrow(), [None]);
	assert!(!shared.scratch.path().join(PUSH_LEDGER_DAMAGED).exists());
	assert!(fs::symlink_metadata(&path)
		.unwrap()
		.file_type()
		.is_symlink());

	fs::remove_file(&path).unwrap();
	fs::rename(&aside, &path).unwrap();
	assert_eq!(fs::read(&path).unwrap(), before);
	assert!(shared.ledger().paired());
}

#[test]
fn ledger_defaults_written_again_after_the_move_count_as_damage() {
	let shared = Shared::written_before_app_keys();
	assert!(!shared.ledger().seen_before("bb").unwrap());
	shared.preferences.put(
		"push.ledger.instance",
		Preference::Text("relay-b".to_owned()),
	);

	let ledger = shared.ledger();
	assert!(ledger.stopping());
	let effects = Effects::default();
	assert!(KillSwitch::isolated(&ledger, &effects).settled());
	assert!(shared.scratch.path().join(PUSH_LEDGER_DAMAGED).exists());
	assert!(!shared.preferences.contains("push.ledger.instance"));
	assert_eq!(
		table(&shared).values.into_keys().collect::<Vec<_>>(),
		[
			"orphaned_profile",
			"orphaned_tokens",
			"stop",
			"unenrolls_barred"
		]
	);
	assert!(table(&shared).sealed.is_empty());
	assert!(!ledger.paired());
	assert_eq!(
		ledger.orphans().map(|orphans| orphans.tokens),
		Some(["fid:APA91bX".to_owned()].into())
	);
	assert_eq!(ledger.take_stop().unwrap(), Some(Stop::Damaged));
}

#[test]
fn a_downgrade_repair_hands_every_undeleted_token_over_for_deletion() {
	let shared = Shared::written_before_app_keys();
	shared.ledger().seen_before("bb").unwrap();
	shared.preferences.put(
		"push.ledger.profile_id",
		Preference::Text("1001".to_owned()),
	);
	shared.preferences.put(
		"push.ledger.fcm_token",
		Preference::Text("fid:DOWNGRADED".to_owned()),
	);

	let ledger = shared.ledger();
	assert!(ledger.stopping());
	let effects = Effects::default();
	assert!(KillSwitch::isolated(&ledger, &effects).settled());
	assert_eq!(
		ledger
			.orphans()
			.map(|orphans| (orphans.profile_id, orphans.tokens)),
		Some((
			"1001".to_owned(),
			["fid:APA91bX".to_owned(), "fid:DOWNGRADED".to_owned()].into()
		))
	);
	assert_eq!(
		effects.done(),
		[
			"abort setup",
			"cancel jobs",
			"schedule orphan cleanup",
			"leave relay",
			"delete orphans promptly",
		]
	);
}

#[test]
fn defaults_the_move_left_behind_unchanged_are_finished_off_without_a_stop() {
	let shared = Shared::written_before_app_keys();
	let left_behind: Vec<(String, Preference)> = shared
		.preferences
		.keys()
		.into_iter()
		.filter(|key| key.starts_with("push.ledger."))
		.map(|key| {
			let value = shared.preferences.value(&key).unwrap();
			(key, value)
		})
		.collect();
	assert!(!shared.ledger().seen_before("bb").unwrap());
	for (key, value) in &left_behind {
		shared.preferences.put(key, value.clone());
	}

	let ledger = shared.ledger();
	assert!(!ledger.store().damaged());
	assert!(!ledger.stopping());
	assert!(ledger.paired());
	assert_eq!(ledger.fcm_token().as_deref(), Some("fid:APA91bX"));
	assert!(!ledger.seen_before("cc").unwrap());
	assert!(shared
		.preferences
		.keys()
		.iter()
		.all(|key| !key.starts_with("push.ledger.")));
	assert!(ledger.paired());
}

#[test]
fn a_ledger_default_the_move_never_saw_is_a_downgrade() {
	let shared = Shared::written_before_app_keys();
	assert!(!shared.ledger().seen_before("bb").unwrap());
	shared.preferences.put(
		"push.ledger.broken",
		Preference::Text("record_gone".to_owned()),
	);

	let ledger = shared.ledger();
	assert!(ledger.store().damaged());
	assert!(ledger.stopping());
}

#[test]
fn a_downgrade_repair_hands_the_latest_accounts_tokens_over_and_counts_the_others_it_drops(
) {
	let shared = Shared::written_before_app_keys();
	assert!(!shared.ledger().seen_before("bb").unwrap());
	shared.preferences.put(
		"push.ledger.profile_id",
		Preference::Text("2002".to_owned()),
	);
	shared.preferences.put(
		"push.ledger.fcm_token",
		Preference::Text("fid:LATEST".to_owned()),
	);
	let dropped = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
	let counted = std::sync::Arc::clone(&dropped);
	let ledger = Ledger::new(shared.store(), || NOW)
		.on_tokens_dropped(move |count| counted.lock().unwrap().push(count));

	let effects = Effects::default();
	assert!(KillSwitch::isolated(&ledger, &effects).settled());
	assert_eq!(
		ledger
			.orphans()
			.map(|orphans| (orphans.profile_id, orphans.tokens)),
		Some(("2002".to_owned(), ["fid:LATEST".to_owned()].into()))
	);
	assert_eq!(*dropped.lock().unwrap(), [1]);
	assert!(!ledger.store().contains("repair_dropped_tokens"));
	assert!(KillSwitch::isolated(&ledger, &effects).settled());
	assert_eq!(*dropped.lock().unwrap(), [1]);
}
