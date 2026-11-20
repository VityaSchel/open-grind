use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::future::{ready, Future};
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use crate::credential::Credential;
pub(crate) use crate::fixtures::{
	private_key, raw_signature, reference_key, REFERENCE_PUBLIC,
	REFERENCE_SCALAR,
};
use crate::hex;
use crate::ledger::{Edit, Ledger, RelayCommitment, Store};
use crate::registrar::{RelayAnswer, TokenRegistry};
use crate::relay_key::RelayKey;

pub(crate) const SMALL_PUBLIC: &str = concat!(
	"04",
	"dc7cecff045d94a8b74b34e397899baef9c22554d69132621005aeb8ba473a30",
	"6396e07f1b9f5eb7bc1aa09437b9abf61646722972a80b187d56e600e96f1248",
);

pub(crate) const PUSH_JSON: &str =
	r#"{"type":"push","ts":1793000000,"data":{"body":"hey"}}"#;

pub(crate) fn resync_json() -> String {
	format!(
		r#"{{"type":"resync","ts":1793000000,"fcmToken":"fid:APA91bX","relayKey":"{REFERENCE_PUBLIC}"}}"#
	)
}

pub(crate) fn small_key() -> RelayKey {
	RelayKey::from_hex(SMALL_PUBLIC).expect("small key")
}

pub(crate) fn bytes(hex: &str) -> Vec<u8> {
	hex::decode(hex).expect("hex fixture")
}

pub(crate) fn ready_now<F: Future>(future: F) -> F::Output {
	let mut future = pin!(future);
	match future
		.as_mut()
		.poll(&mut Context::from_waker(Waker::noop()))
	{
		Poll::Ready(output) => output,
		Poll::Pending => panic!("the future waited on something"),
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stored {
	String(String),
	Long(i64),
	Strings(BTreeSet<String>),
}

pub(crate) fn text(value: &str) -> Stored {
	Stored::String(value.to_owned())
}

pub(crate) fn set(values: &[&str]) -> BTreeSet<String> {
	values.iter().map(|value| (*value).to_owned()).collect()
}

#[derive(Default)]
pub(crate) struct MemoryStore {
	pub(crate) values: RefCell<BTreeMap<String, Stored>>,
	pub(crate) writes: Cell<usize>,
}

impl Store for MemoryStore {
	fn keys(&self) -> BTreeSet<String> {
		self.values.borrow().keys().cloned().collect()
	}

	fn string(&self, key: &str) -> Option<String> {
		match self.values.borrow().get(key) {
			Some(Stored::String(value)) => Some(value.clone()),
			_ => None,
		}
	}

	fn long(&self, key: &str) -> Option<i64> {
		match self.values.borrow().get(key) {
			Some(Stored::Long(value)) => Some(*value),
			_ => None,
		}
	}

	fn strings(&self, key: &str) -> BTreeSet<String> {
		match self.values.borrow().get(key) {
			Some(Stored::Strings(values)) => values.clone(),
			_ => BTreeSet::new(),
		}
	}

	fn contains(&self, key: &str) -> bool {
		self.values.borrow().contains_key(key)
	}

	fn edit(&self, edits: Vec<Edit>) {
		let mut values = self.values.borrow_mut();
		for edit in edits {
			match edit {
				Edit::PutString { key, value } => {
					values.insert(key, Stored::String(value));
				}
				Edit::PutLong { key, value } => {
					values.insert(key, Stored::Long(value));
				}
				Edit::PutStrings {
					key,
					values: strings,
				} => {
					values.insert(key, Stored::Strings(strings));
				}
				Edit::Remove { key } => {
					values.remove(&key);
				}
			}
		}
		self.writes.set(self.writes.get() + 1);
	}
}

pub(crate) const NOW: i64 = 1_793_000_000;
pub(crate) const DAY: i64 = 86_400;
pub(crate) const PROFILE: &str = "1001";
pub(crate) const OTHER_PROFILE: &str = "2002";
pub(crate) const DEVICE_TOKEN: &str = concat!(
	"5f2c9a0e4b7d1c3e8a6f0b2d4c6e8a0f",
	"1b3d5f7a9c2e4a6c8e0b2d4f6a8c0e1d",
);
pub(crate) const P256DH: &str = concat!(
	"BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-",
	"AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
);
pub(crate) const AUTH_SECRET: &str = "BTBZMqHH6r4Tts7J_aSIgg";

type Answer = Box<dyn Fn(&str) -> RelayAnswer>;

pub(crate) struct FakeGrindr {
	pub(crate) register_answer: RefCell<Answer>,
	pub(crate) unregister_answer: RefCell<Answer>,
	pub(crate) calls: RefCell<Vec<String>>,
}

impl FakeGrindr {
	fn new() -> FakeGrindr {
		FakeGrindr {
			register_answer: RefCell::new(Box::new(|_| RelayAnswer::Accepted)),
			unregister_answer: RefCell::new(Box::new(|_| {
				RelayAnswer::Accepted
			})),
			calls: RefCell::new(Vec::new()),
		}
	}

	pub(crate) fn answer_registers(
		&self,
		answer: impl Fn(&str) -> RelayAnswer + 'static,
	) {
		*self.register_answer.borrow_mut() = Box::new(answer);
	}

	pub(crate) fn answer_unregisters(
		&self,
		answer: impl Fn(&str) -> RelayAnswer + 'static,
	) {
		*self.unregister_answer.borrow_mut() = Box::new(answer);
	}

	pub(crate) fn calls(&self) -> Vec<String> {
		self.calls.borrow().clone()
	}
}

impl TokenRegistry for FakeGrindr {
	fn register(
		&self,
		token: &str,
		profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send {
		self.calls
			.borrow_mut()
			.push(format!("register {token} {profile_id}"));
		ready((self.register_answer.borrow())(token))
	}

	fn unregister(
		&self,
		token: &str,
		profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send {
		self.calls
			.borrow_mut()
			.push(format!("unregister {token} {profile_id}"));
		ready((self.unregister_answer.borrow())(token))
	}
}

pub(crate) struct PairingBench {
	pub(crate) ledger: Ledger<MemoryStore>,
	pub(crate) grindr: FakeGrindr,
}

pub(crate) struct Pairing<'a> {
	pub(crate) instance: &'a str,
	pub(crate) key: &'a str,
	pub(crate) token: &'a str,
	pub(crate) profile_id: &'a str,
	pub(crate) ts: i64,
}

impl Default for Pairing<'_> {
	fn default() -> Self {
		Pairing {
			instance: "relay-a",
			key: REFERENCE_PUBLIC,
			token: "id:t1",
			profile_id: PROFILE,
			ts: NOW,
		}
	}
}

impl PairingBench {
	pub(crate) fn new() -> PairingBench {
		PairingBench {
			ledger: Ledger::new(MemoryStore::default(), || NOW),
			grindr: FakeGrindr::new(),
		}
	}

	pub(crate) fn store(&self) -> &MemoryStore {
		self.ledger.store()
	}

	pub(crate) fn values(&self) -> BTreeMap<String, Stored> {
		self.store().values.borrow().clone()
	}

	pub(crate) fn writes(&self) -> usize {
		self.store().writes.get()
	}

	pub(crate) fn pair(&self, pairing: Pairing<'_>) -> Option<String> {
		self.ledger.commit(&RelayCommitment {
			instance: pairing.instance.to_owned(),
			relay_key_hex: pairing.key.to_owned(),
			profile_id: pairing.profile_id.to_owned(),
			fcm_token: pairing.token.to_owned(),
			to: Some(DEVICE_TOKEN.to_owned()),
			p256dh: P256DH.to_owned(),
			credential: Credential::Auth(AUTH_SECRET.to_owned()),
			resync_ts: pairing.ts,
		})
	}

	pub(crate) fn pair_instance(&self, instance: &str) -> Option<String> {
		self.pair(Pairing {
			instance,
			..Pairing::default()
		})
	}

	pub(crate) fn pair_token(&self, instance: &str, token: &str) {
		self.pair(Pairing {
			instance,
			token,
			..Pairing::default()
		});
	}
}
