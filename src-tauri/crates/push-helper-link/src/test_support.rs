use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Deref;

use relay_protocol::{
	Credential, Edit, KillSwitch, Ledger, RelayKey, Shutdown, Stop, StopRetry,
	Store, Unwritten,
};
use serde_json::{json, Map, Value};

use crate::answer::{Answer, AnswerMessage, BrokenCause, EnrollmentState};
use crate::key::{AccountTag, PairingKey};
use crate::link::{read_link, seal_link, Route, SealedLink};
use crate::seal::{self, Nonce};
use crate::server::CustomServer;
use crate::template::NotificationTemplate;

pub(crate) const RELAY_KEY: &str = concat!(
	"04",
	"60fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb6",
	"7903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299",
);
pub(crate) const VAPID_KEY: &str = concat!(
	"04",
	"dc7cecff045d94a8b74b34e397899baef9c22554d69132621005aeb8ba473a30",
	"6396e07f1b9f5eb7bc1aa09437b9abf61646722972a80b187d56e600e96f1248",
);
pub(crate) const P256DH: &str =
	"BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4";
pub(crate) const APP_KEY: &str = "BTBZMqHH6r4Tts7J_aSIgg";
pub(crate) const FCM_TOKEN: &str = "fid:APA91bX";
pub(crate) const ACCOUNT: &str = "AAECAwQFBgcICQoLDA0ODw";

pub(crate) fn bytes(hex: &str) -> Vec<u8> {
	(0..hex.len())
		.step_by(2)
		.map(|start| u8::from_str_radix(&hex[start..start + 2], 16).unwrap())
		.collect()
}

pub(crate) fn relay_key() -> RelayKey {
	RelayKey::from_hex(RELAY_KEY).unwrap()
}

pub(crate) fn account() -> AccountTag {
	AccountTag::parse(ACCOUNT).unwrap()
}

pub(crate) fn key() -> PairingKey {
	PairingKey::from_bytes(&(0u8..32).collect::<Vec<u8>>()).unwrap()
}

pub(crate) fn custom_server() -> CustomServer {
	CustomServer::new(
		"https://relay.example.org",
		relay_key(),
		&bytes(VAPID_KEY),
	)
	.unwrap()
}

pub(crate) fn small_template() -> NotificationTemplate {
	NotificationTemplate::from_value(json!({
		"v": 1,
		"rev": 3,
		"lang": "de",
		"strings": {
			"fallback": "Neue Mitteilung",
			"someone": "Jemand",
		},
		"grindrKeys": { "SOMEONE_TITLE": "someone" },
		"drop": [{ "present": "_ab" }],
		"rules": [{ "do": "drop" }],
		"kinds": {},
	}))
	.unwrap()
}

pub(crate) fn answer_members(answer: &Answer) -> Map<String, Value> {
	let mut members = Map::new();
	members.insert("n".to_owned(), Value::from(answer.counter));
	members.insert(
		"account".to_owned(),
		Value::String(answer.account.as_str().to_owned()),
	);
	match &answer.message {
		AnswerMessage::Paired(paired) => {
			let Credential::AppKey(app_key) = &paired.enrollment.credential
			else {
				panic!("a paired answer carries an app key");
			};
			members.insert("type".to_owned(), json!("paired"));
			members.insert(
				"state".to_owned(),
				json!(match paired.state {
					EnrollmentState::Ready => "ready",
					EnrollmentState::Registering => "registering",
				}),
			);
			members
				.insert("p256dh".to_owned(), json!(paired.enrollment.p256dh));
			members.insert("appKey".to_owned(), json!(app_key));
			members
				.insert("relayKey".to_owned(), json!(paired.relay_key.hex()));
			if let Some(token) = &paired.fcm_token {
				members.insert("fcmToken".to_owned(), json!(token));
			}
		}
		AnswerMessage::Broken(broken) => {
			members.insert("type".to_owned(), json!("broken"));
			members.insert(
				"cause".to_owned(),
				json!(match broken.cause {
					BrokenCause::Verification => "verification",
					BrokenCause::Damaged => "damaged",
				}),
			);
			members.insert("code".to_owned(), json!(broken.code));
			members.insert("ts".to_owned(), json!(broken.ts));
		}
		AnswerMessage::Refused => {
			members.insert("type".to_owned(), json!("refused"));
		}
		AnswerMessage::Later {
			retry_after_seconds,
		} => {
			members.insert("type".to_owned(), json!("later"));
			if let Some(seconds) = retry_after_seconds {
				members.insert("retryAfter".to_owned(), json!(seconds));
			}
		}
		AnswerMessage::Unpaired => {
			members.insert("type".to_owned(), json!("unpaired"));
		}
	}
	members
}

pub(crate) fn answer_link(
	key: &PairingKey,
	answer: &Answer,
	nonce: Nonce,
) -> SealedLink {
	seal_link(Route::PushHelper, key, answer_members(answer), nonce).unwrap()
}

pub(crate) fn raw_answer_link(key: &PairingKey, json: &str) -> String {
	let sealed =
		seal::seal(key, Route::PushHelper, json.as_bytes(), Nonce::Random)
			.unwrap();
	format!("opengrind://push-helper?v=1&m={sealed}")
}

pub(crate) fn opened_request(
	link: &SealedLink,
	key: &PairingKey,
) -> Map<String, Value> {
	let read = read_link(link.as_str()).unwrap();
	assert_eq!(read.route, link.route());
	let json = seal::open(key, read.route, &read.sealed).unwrap();
	serde_json::from_slice(&json).unwrap()
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Stored {
	Text(String),
	Long(i64),
	Texts(BTreeSet<String>),
}

#[derive(Default)]
pub(crate) struct MemoryStore {
	values: RefCell<BTreeMap<String, Stored>>,
}

impl Store for MemoryStore {
	fn keys(&self) -> BTreeSet<String> {
		self.values.borrow().keys().cloned().collect()
	}

	fn string(&self, key: &str) -> Option<String> {
		match self.values.borrow().get(key) {
			Some(Stored::Text(value)) => Some(value.clone()),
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
			Some(Stored::Texts(values)) => values.clone(),
			_ => BTreeSet::new(),
		}
	}

	fn contains(&self, key: &str) -> bool {
		self.values.borrow().contains_key(key)
	}

	fn edit(&self, edits: Vec<Edit>) -> Result<(), Unwritten> {
		let mut values = self.values.borrow_mut();
		for edit in edits {
			match edit {
				Edit::PutString { key, value } => {
					values.insert(key, Stored::Text(value));
				}
				Edit::PutLong { key, value } => {
					values.insert(key, Stored::Long(value));
				}
				Edit::PutStrings { key, values: texts } => {
					values.insert(key, Stored::Texts(texts));
				}
				Edit::Remove { key } => {
					values.remove(&key);
				}
			}
		}
		Ok(())
	}
}

pub(crate) fn relay_ledger() -> Ledger<MemoryStore> {
	Ledger::new(MemoryStore::default(), || 1_795_000_000)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
	AbortSetup,
	CancelJobs,
	UnregisterDistributor,
	OrphanCleanup,
	LeaveRelay,
	DeleteOrphansPromptly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stuck;

impl From<Unwritten> for Stuck {
	fn from(_: Unwritten) -> Stuck {
		Stuck
	}
}

#[derive(Default)]
pub(crate) struct Phone {
	stuck: Cell<bool>,
	steps: RefCell<Vec<Step>>,
	retries: RefCell<Vec<Option<Stop>>>,
}

impl Phone {
	pub(crate) fn get_stuck(&self, stuck: bool) {
		self.stuck.set(stuck);
	}

	pub(crate) fn steps(&self) -> Vec<Step> {
		self.steps.borrow().clone()
	}

	pub(crate) fn retries(&self) -> Vec<Option<Stop>> {
		self.retries.borrow().clone()
	}

	fn step(&self, step: Step) -> Result<(), Stuck> {
		if self.stuck.get() {
			return Err(Stuck);
		}
		self.steps.borrow_mut().push(step);
		Ok(())
	}
}

impl Shutdown for Phone {
	type Failure = Stuck;

	fn abort_setup(&self) -> Result<(), Stuck> {
		self.step(Step::AbortSetup)
	}

	fn cancel_jobs(&self) -> Result<(), Stuck> {
		self.step(Step::CancelJobs)
	}

	fn unregister_distributor(&self, _instance: &str) -> Result<(), Stuck> {
		self.step(Step::UnregisterDistributor)
	}

	fn schedule_orphan_cleanup(&self) -> Result<(), Stuck> {
		self.step(Step::OrphanCleanup)
	}

	fn leave_relay(&self) -> Result<(), Stuck> {
		self.step(Step::LeaveRelay)
	}

	fn delete_orphans_promptly(&self) -> Result<(), Stuck> {
		self.step(Step::DeleteOrphansPromptly)
	}

	fn schedule_stop_retry(&self, retry: StopRetry<Stuck>) {
		self.retries.borrow_mut().push(retry.stop);
	}
}

pub(crate) struct TestRelay {
	pub(crate) ledger: Ledger<MemoryStore>,
	pub(crate) phone: Phone,
}

impl TestRelay {
	pub(crate) fn new() -> TestRelay {
		TestRelay {
			ledger: relay_ledger(),
			phone: Phone::default(),
		}
	}

	pub(crate) fn kill_switch(&self) -> KillSwitch<'_, MemoryStore, Phone> {
		KillSwitch::isolated(&self.ledger, &self.phone)
	}
}

impl Deref for TestRelay {
	type Target = Ledger<MemoryStore>;

	fn deref(&self) -> &Ledger<MemoryStore> {
		&self.ledger
	}
}
