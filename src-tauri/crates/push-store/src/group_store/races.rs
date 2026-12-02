use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::thread::{self, ThreadId};
use std::time::Duration;

use relay_protocol::{Credential, Ledger, RelayCommitment, Store};

use super::GroupStore;
use crate::backends::{Preference, Preferences, Unavailable, Vault};
use crate::group::{GroupFile, LedgerFile, PUSH_LOCK_FILE};
use crate::scratch::Scratch;
use crate::sealing::SealingKey;

const NOW: i64 = 1_793_000_000;
const PATIENCE: Duration = Duration::from_secs(10);
const RELAY_KEY: &str = concat!(
	"04",
	"60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb6",
	"7903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299",
);

#[derive(Default)]
struct SharedVault {
	items: Mutex<BTreeMap<String, Vec<u8>>>,
}

impl Vault for SharedVault {
	fn read(&self, account: &str) -> Result<Option<Vec<u8>>, Unavailable> {
		Ok(self.items.lock().unwrap().get(account).cloned())
	}

	fn write(&self, account: &str, secret: &[u8]) -> Result<(), Unavailable> {
		self.items
			.lock()
			.unwrap()
			.insert(account.to_owned(), secret.to_vec());
		Ok(())
	}

	fn delete(&self, account: &str) -> Result<(), Unavailable> {
		self.items.lock().unwrap().remove(account);
		Ok(())
	}
}

#[derive(Default)]
struct SharedPreferences {
	values: Mutex<BTreeMap<String, Preference>>,
}

impl SharedPreferences {
	fn value(&self, key: &str) -> Option<Preference> {
		self.values.lock().unwrap().get(key).cloned()
	}
}

impl Preferences for SharedPreferences {
	fn keys(&self) -> BTreeSet<String> {
		self.values.lock().unwrap().keys().cloned().collect()
	}

	fn contains(&self, key: &str) -> bool {
		self.values.lock().unwrap().contains_key(key)
	}

	fn text(&self, key: &str) -> Option<String> {
		match self.value(key)? {
			Preference::Text(text) => Some(text),
			_ => None,
		}
	}

	fn number(&self, key: &str) -> Option<i64> {
		match self.value(key)? {
			Preference::Number(number) => Some(number),
			_ => None,
		}
	}

	fn flag(&self, key: &str) -> Option<bool> {
		match self.value(key)? {
			Preference::Flag(flag) => Some(flag),
			_ => None,
		}
	}

	fn list(&self, key: &str) -> Option<Vec<String>> {
		match self.value(key)? {
			Preference::List(list) => Some(list),
			_ => None,
		}
	}

	fn put(&self, key: &str, value: Preference) {
		self.values.lock().unwrap().insert(key.to_owned(), value);
	}

	fn remove(&self, key: &str) {
		self.values.lock().unwrap().remove(key);
	}
}

#[derive(Default)]
struct Meeting {
	pausing: Option<ThreadId>,
	paused: bool,
	other_blocked: bool,
	other_done: bool,
}

#[derive(Default)]
struct Rendezvous {
	meeting: Mutex<Meeting>,
	changed: Condvar,
}

impl Rendezvous {
	fn meeting(&self) -> MutexGuard<'_, Meeting> {
		self.meeting.lock().unwrap()
	}

	fn wait_while(
		&self,
		meeting: MutexGuard<'_, Meeting>,
		waiting: impl FnMut(&mut Meeting) -> bool,
	) {
		let (met, timeout) = self
			.changed
			.wait_timeout_while(meeting, PATIENCE, waiting)
			.unwrap();
		drop(met);
		assert!(!timeout.timed_out(), "the two processes never met");
	}

	fn pause_at_next_read(&self) {
		self.meeting().pausing = Some(thread::current().id());
	}

	fn until_paused(&self) {
		self.wait_while(self.meeting(), |meeting| !meeting.paused);
	}

	fn other_blocked(&self) {
		self.meeting().other_blocked = true;
		self.changed.notify_all();
	}

	fn other_done(&self) {
		self.meeting().other_done = true;
		self.changed.notify_all();
	}

	fn meet(&self) {
		let mut meeting = self.meeting();
		if meeting.pausing != Some(thread::current().id()) {
			return;
		}
		meeting.pausing = None;
		meeting.paused = true;
		self.changed.notify_all();
		self.wait_while(meeting, |meeting| {
			!meeting.other_blocked && !meeting.other_done
		});
	}
}

struct PausingFile<'g> {
	file: GroupFile,
	scratch: &'g Scratch,
	rendezvous: &'g Rendezvous,
}

impl LedgerFile for PausingFile<'_> {
	type Held = File;

	fn hold(&self) -> Result<File, Unavailable> {
		let lock = File::options()
			.create(true)
			.truncate(false)
			.write(true)
			.open(self.scratch.path().join(PUSH_LOCK_FILE))
			.map_err(|_| Unavailable)?;
		if lock.try_lock().is_err() {
			self.rendezvous.other_blocked();
			lock.lock().map_err(|_| Unavailable)?;
		}
		Ok(lock)
	}

	fn read(&self) -> Result<Option<Vec<u8>>, Unavailable> {
		let read = self.file.read();
		self.rendezvous.meet();
		read
	}

	fn replace(&self, bytes: &[u8]) -> Result<(), Unavailable> {
		self.file.replace(bytes)
	}

	fn keep_damaged(&self) -> Result<(), Unavailable> {
		self.file.keep_damaged()
	}

	fn remove(&self) -> Result<(), Unavailable> {
		self.file.remove()
	}
}

type Shared<'g> =
	GroupStore<&'g SharedVault, &'g SharedPreferences, PausingFile<'g>>;

#[derive(Default)]
struct Group {
	vault: SharedVault,
	preferences: SharedPreferences,
	scratch: Scratch,
	rendezvous: Rendezvous,
}

impl Group {
	fn new() -> Group {
		Group::default()
	}

	fn ledger(&self) -> Ledger<Shared<'_>> {
		Ledger::new(
			GroupStore::new(
				&self.vault,
				&self.preferences,
				SealingKey::from_bytes(&[7; 32]).unwrap(),
				PausingFile {
					file: GroupFile::new(self.scratch.path().to_owned()),
					scratch: &self.scratch,
					rendezvous: &self.rendezvous,
				},
			),
			|| NOW,
		)
	}

	fn paired(&self, token: &str) -> &Group {
		self.ledger()
			.commit(&RelayCommitment {
				instance: "relay-a".to_owned(),
				relay_key_hex: RELAY_KEY.to_owned(),
				profile_id: "1001".to_owned(),
				fcm_token: Some(token.to_owned()),
				to: None,
				p256dh: "BCVxsr7N".to_owned(),
				credential: Credential::AppKey(
					"q83vEjRWeJCrze8SNFZ4kA".to_owned(),
				),
				resync_ts: NOW,
			})
			.unwrap();
		self
	}

	fn race(
		&self,
		app: impl FnOnce(&Ledger<Shared<'_>>) + Send,
		extension: impl FnOnce(&Ledger<Shared<'_>>) + Send,
	) {
		thread::scope(|scope| {
			let first = scope.spawn(|| {
				let ledger = self.ledger();
				self.rendezvous.pause_at_next_read();
				app(&ledger);
			});
			self.rendezvous.until_paused();
			let second = scope.spawn(|| {
				extension(&self.ledger());
				self.rendezvous.other_done();
			});
			first.join().unwrap();
			second.join().unwrap();
		});
	}
}

fn set(values: &[&str]) -> BTreeSet<String> {
	values.iter().map(|value| (*value).to_owned()).collect()
}

#[test]
fn the_app_and_the_extension_remembering_signatures_at_once_keep_both() {
	let group = Group::new();
	group.paired("id:t1").race(
		|app| assert!(!app.seen_before("aa").unwrap()),
		|extension| assert!(!extension.seen_before("bb").unwrap()),
	);
	assert_eq!(
		group.ledger().store().string("seen").as_deref(),
		Some("aa,bb")
	);
}

#[test]
fn registrations_two_processes_record_at_once_are_both_kept() {
	let group = Group::new();
	group.paired("id:t2").race(
		|app| app.record_registered("id:t0").unwrap(),
		|extension| extension.record_registered("id:t1").unwrap(),
	);
	assert_eq!(group.ledger().pending_delete(), set(&["id:t0", "id:t1"]));
}

#[test]
fn orphans_two_processes_delete_at_once_are_both_gone() {
	let group = Group::new();
	group.paired("id:t0").paired("id:t1");
	group.ledger().forget(None).unwrap();
	assert_eq!(
		group.ledger().orphans().map(|orphans| orphans.tokens),
		Some(set(&["id:t0", "id:t1"]))
	);
	group.race(
		|app| app.orphan_deleted("id:t0").unwrap(),
		|extension| extension.orphan_deleted("id:t1").unwrap(),
	);
	assert_eq!(group.ledger().orphans(), None);
}
