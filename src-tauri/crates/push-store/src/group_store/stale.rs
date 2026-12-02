use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use relay_protocol::{Credential, Ledger, RelayCommitment, Stop};

use super::GroupStore;
use crate::backends::{Preference, Preferences};
use crate::group::GroupFile;
use crate::memory::MemoryVault;
use crate::scratch::Scratch;
use crate::sealing::SealingKey;

const NOW: i64 = 1_793_000_000;
const RELAY_KEY: &str = concat!(
	"04",
	"60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb6",
	"7903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299",
);

#[derive(Default)]
struct Disk {
	values: RefCell<BTreeMap<String, Preference>>,
}

struct ProcessDefaults<'d> {
	disk: &'d Disk,
	cache: RefCell<BTreeMap<String, Preference>>,
}

impl<'d> ProcessDefaults<'d> {
	fn launch(disk: &'d Disk) -> ProcessDefaults<'d> {
		ProcessDefaults {
			disk,
			cache: RefCell::new(disk.values.borrow().clone()),
		}
	}

	fn value(&self, key: &str) -> Option<Preference> {
		self.cache.borrow().get(key).cloned()
	}
}

impl Preferences for ProcessDefaults<'_> {
	fn keys(&self) -> BTreeSet<String> {
		self.cache.borrow().keys().cloned().collect()
	}

	fn contains(&self, key: &str) -> bool {
		self.cache.borrow().contains_key(key)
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
		self.cache
			.borrow_mut()
			.insert(key.to_owned(), value.clone());
		self.disk.values.borrow_mut().insert(key.to_owned(), value);
	}

	fn remove(&self, key: &str) {
		self.cache.borrow_mut().remove(key);
		self.disk.values.borrow_mut().remove(key);
	}
}

#[derive(Default)]
struct Phone {
	vault: MemoryVault,
	disk: Disk,
	scratch: Scratch,
}

type Process<'p> = Ledger<GroupStore<&'p MemoryVault, ProcessDefaults<'p>>>;

impl Phone {
	fn launch(&self) -> Process<'_> {
		Ledger::new(
			GroupStore::new(
				&self.vault,
				ProcessDefaults::launch(&self.disk),
				SealingKey::from_bytes(&[7; 32]).unwrap(),
				GroupFile::new(self.scratch.path().to_owned()),
			),
			|| NOW,
		)
	}

	fn paired() -> Phone {
		let phone = Phone::default();
		phone
			.launch()
			.commit(&RelayCommitment {
				instance: "relay-a".to_owned(),
				relay_key_hex: RELAY_KEY.to_owned(),
				profile_id: "1001".to_owned(),
				fcm_token: Some("fid:APA91bX".to_owned()),
				to: None,
				p256dh: "BCVxsr7N".to_owned(),
				credential: Credential::AppKey(
					"q83vEjRWeJCrze8SNFZ4kA".to_owned(),
				),
				resync_ts: NOW,
			})
			.unwrap();
		phone
	}
}

#[test]
fn a_stop_the_app_begins_survives_a_later_write_by_an_extension_that_read_before_it(
) {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let phone = Phone::paired();
		let extension = phone.launch();
		assert!(extension.paired());
		let app = phone.launch();

		app.begin_stop(stop).unwrap();
		assert!(!extension.seen_before("aa").unwrap());

		let relaunched = phone.launch();
		assert_eq!(relaunched.unfinished_stop(), Some(stop), "{stop:?}");
		assert!(relaunched.stopping(), "{stop:?}");
		assert!(extension.stopping(), "{stop:?}");
	}
}

#[test]
fn a_seen_ring_write_by_an_extension_that_read_before_a_stop_never_brings_the_pairing_back(
) {
	let phone = Phone::paired();
	let extension = phone.launch();
	assert!(extension.paired());
	let app = phone.launch();

	app.forget(Some(Stop::Unverified)).unwrap();
	assert!(!extension.seen_before("aa").unwrap());

	let relaunched = phone.launch();
	assert!(!relaunched.paired());
	assert_eq!(relaunched.instance(), None);
	assert_eq!(relaunched.relay_key(), None);
	assert_eq!(relaunched.fcm_token(), None);
	assert_eq!(relaunched.take_stop().unwrap(), Some(Stop::Unverified));
}
