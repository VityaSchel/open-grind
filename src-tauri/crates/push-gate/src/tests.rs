use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::future::{ready, Future};
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use push_client::{
	Answered, Confirm, Confirmation, Credential, Destination, PushError,
	Record, Registration, ServerKeys, Subscription, Transient, Update,
	VapidKey,
};
use relay_protocol::fixtures::REFERENCE_PUBLIC;
use relay_protocol::{
	Edit, KillSwitch, Ledger, RelayCommitment, RelayKey, Shutdown, Stop,
	StopRetry, Store, Unwritten,
};

use super::{Gated, GatedServer, PushServer};

const NOW: i64 = 1_793_000_000;
const P256DH: &str = concat!(
	"BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-",
	"AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
);

fn ready_now<F: Future>(future: F) -> F::Output {
	match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
		Poll::Ready(output) => output,
		Poll::Pending => panic!("the future waited on something"),
	}
}

#[derive(Default)]
struct MemoryStore {
	values: RefCell<BTreeMap<String, Edit>>,
}

impl Store for MemoryStore {
	fn keys(&self) -> BTreeSet<String> {
		self.values.borrow().keys().cloned().collect()
	}

	fn string(&self, key: &str) -> Option<String> {
		match self.values.borrow().get(key)? {
			Edit::PutString { value, .. } => Some(value.clone()),
			_ => None,
		}
	}

	fn long(&self, key: &str) -> Option<i64> {
		match self.values.borrow().get(key)? {
			Edit::PutLong { value, .. } => Some(*value),
			_ => None,
		}
	}

	fn strings(&self, key: &str) -> BTreeSet<String> {
		match self.values.borrow().get(key) {
			Some(Edit::PutStrings { values, .. }) => values.clone(),
			_ => BTreeSet::new(),
		}
	}

	fn contains(&self, key: &str) -> bool {
		self.values.borrow().contains_key(key)
	}

	fn edit(&self, edits: Vec<Edit>) -> Result<(), Unwritten> {
		let mut values = self.values.borrow_mut();
		for edit in edits {
			match &edit {
				Edit::Remove { key } => {
					values.remove(key);
				}
				Edit::PutString { key, .. }
				| Edit::PutLong { key, .. }
				| Edit::PutStrings { key, .. } => {
					values.insert(key.clone(), edit.clone());
				}
			}
		}
		Ok(())
	}
}

struct Stuck;

impl From<Unwritten> for Stuck {
	fn from(_: Unwritten) -> Stuck {
		Stuck
	}
}

struct Phone {
	stuck: bool,
}

impl Phone {
	fn effect(&self) -> Result<(), Stuck> {
		if self.stuck {
			Err(Stuck)
		} else {
			Ok(())
		}
	}
}

impl Shutdown for Phone {
	type Failure = Stuck;

	fn abort_setup(&self) -> Result<(), Stuck> {
		self.effect()
	}

	fn cancel_jobs(&self) -> Result<(), Stuck> {
		self.effect()
	}

	fn unregister_distributor(&self, _instance: &str) -> Result<(), Stuck> {
		self.effect()
	}

	fn schedule_orphan_cleanup(&self) -> Result<(), Stuck> {
		self.effect()
	}

	fn leave_relay(&self) -> Result<(), Stuck> {
		self.effect()
	}

	fn delete_orphans_promptly(&self) -> Result<(), Stuck> {
		self.effect()
	}

	fn schedule_stop_retry(&self, _retry: StopRetry<Stuck>) {}
}

#[derive(Default)]
struct Server {
	calls: RefCell<Vec<&'static str>>,
}

impl Server {
	fn called(&self, call: &'static str) {
		self.calls.borrow_mut().push(call);
	}

	fn calls(&self) -> Vec<&'static str> {
		self.calls.borrow().clone()
	}
}

fn server_keys() -> ServerKeys {
	let relay_key = RelayKey::from_hex(REFERENCE_PUBLIC).unwrap();
	let vapid_key = VapidKey::from_base64url(P256DH).unwrap();
	ServerKeys {
		relay_key,
		vapid_key,
	}
}

impl PushServer for Server {
	fn keys(
		&self,
	) -> impl Future<Output = Result<ServerKeys, PushError>> + Send {
		self.called("keys");
		ready(Ok(server_keys()))
	}

	fn enroll(
		&self,
		_subscription: &Subscription,
	) -> impl Future<Output = Result<(), PushError>> + Send {
		self.called("enroll");
		ready(Ok(()))
	}

	fn confirm(
		&self,
		_confirm: Confirm<'_>,
	) -> impl Future<Output = Result<Confirmation, PushError>> + Send {
		self.called("confirm");
		ready(Ok(Confirmation::Registering))
	}

	fn lookup(
		&self,
		_record: &Record,
	) -> impl Future<Output = Result<Registration, PushError>> + Send {
		self.called("lookup");
		ready(Err(PushError::Transient(Transient::Network)))
	}

	fn lookup_answered(
		&self,
		_record: &Record,
	) -> impl Future<Output = Answered<Registration>> + Send {
		self.called("lookup");
		ready(Answered {
			outcome: Err(PushError::Transient(Transient::Network)),
			keys: Some(server_keys()),
		})
	}

	fn update(
		&self,
		_update: Update<'_>,
	) -> impl Future<Output = Result<(), PushError>> + Send {
		self.called("update");
		ready(Ok(()))
	}

	fn unenroll(
		&self,
		_record: &Record,
	) -> impl Future<Output = Result<(), PushError>> + Send {
		self.called("unenroll");
		ready(Ok(()))
	}
}

fn paired_ledger() -> Ledger<MemoryStore> {
	let ledger = Ledger::new(MemoryStore::default(), || NOW);
	ledger
		.commit(&RelayCommitment {
			instance: "official".to_owned(),
			relay_key_hex: REFERENCE_PUBLIC.to_owned(),
			profile_id: "1001".to_owned(),
			fcm_token: Some("id:t1".to_owned()),
			to: None,
			p256dh: P256DH.to_owned(),
			credential: Credential::AppKey("q83vEjRWeJCrze8SNFZ4kA".to_owned()),
			resync_ts: NOW,
		})
		.unwrap();
	ledger
}

type Call = fn(&GatedServer<'_, Server, MemoryStore, Phone>) -> Option<Gated>;

fn calls() -> [(&'static str, Call); 8] {
	[
		("keys", |gated| ready_now(gated.keys()).err()),
		("check", |gated| {
			let pinned = RelayKey::from_hex(REFERENCE_PUBLIC).unwrap();
			ready_now(gated.check(&pinned)).err()
		}),
		("enroll", |gated| {
			ready_now(gated.enroll(&Subscription {
				to: Destination::Apns("5f2c9a0e".to_owned()),
				p256dh: P256DH.to_owned(),
				auth: "BTBZMqHH6r4Tts7J_aSIgg".to_owned(),
			}))
			.err()
		}),
		("confirm", |gated| {
			let subscription = Subscription {
				to: Destination::Apns("5f2c9a0e".to_owned()),
				p256dh: P256DH.to_owned(),
				auth: "BTBZMqHH6r4Tts7J_aSIgg".to_owned(),
			};
			ready_now(gated.confirm(Confirm {
				subscription: &subscription,
				code: "q83vEjRWeJCrze8SNFZ4kA",
			}))
			.err()
		}),
		("lookup", |gated| {
			ready_now(gated.lookup(&Record {
				p256dh: P256DH.to_owned(),
				credential: Credential::AppKey(
					"q83vEjRWeJCrze8SNFZ4kA".to_owned(),
				),
			}))
			.err()
		}),
		("lookup", |gated| {
			ready_now(gated.lookup_answered(&Record {
				p256dh: P256DH.to_owned(),
				credential: Credential::Auth(
					"BTBZMqHH6r4Tts7J_aSIgg".to_owned(),
				),
			}))
			.err()
		}),
		("update", |gated| {
			let subscription = Subscription {
				to: Destination::Apns("5f2c9a0e".to_owned()),
				p256dh: P256DH.to_owned(),
				auth: "BTBZMqHH6r4Tts7J_aSIgg".to_owned(),
			};
			ready_now(gated.update(Update {
				current: &subscription,
				new: &subscription,
			}))
			.err()
		}),
		("unenroll", |gated| {
			ready_now(gated.unenroll(&Record {
				p256dh: P256DH.to_owned(),
				credential: Credential::AppKey(
					"q83vEjRWeJCrze8SNFZ4kA".to_owned(),
				),
			}))
			.err()
		}),
	]
}

#[test]
fn every_server_call_is_refused_while_a_stop_is_unfinished_and_reaches_the_server_otherwise(
) {
	for (name, call) in calls() {
		let ledger = paired_ledger();
		let open = Phone { stuck: false };
		let kill_switch = KillSwitch::isolated(&ledger, &open);
		let server = Server::default();
		let gated = GatedServer::new(&server, &kill_switch);
		let failed = call(&gated);
		assert_ne!(failed, Some(Gated::Refused), "{name}");
		let reached = if name == "check" { "keys" } else { name };
		assert_eq!(server.calls(), [reached], "{name}");

		let stuck = Phone { stuck: true };
		let kill_switch = KillSwitch::isolated(&ledger, &stuck);
		kill_switch.fire_on(Stop::Unverified);
		assert!(kill_switch.unfinished(), "{name}");
		let server = Server::default();
		let gated = GatedServer::new(&server, &kill_switch);
		assert_eq!(call(&gated), Some(Gated::Refused), "{name}");
		assert!(server.calls().is_empty(), "{name}");
	}
}

#[test]
fn a_check_compares_the_server_keys_with_the_pinned_relay_key() {
	let ledger = paired_ledger();
	let open = Phone { stuck: false };
	let kill_switch = KillSwitch::isolated(&ledger, &open);
	let server = Server::default();
	let gated = GatedServer::new(&server, &kill_switch);
	let pinned = RelayKey::from_hex(REFERENCE_PUBLIC).unwrap();
	assert_eq!(ready_now(gated.check(&pinned)), Ok(true));
	let other = RelayKey::from_bytes(server_keys().vapid_key.bytes()).unwrap();
	assert_eq!(ready_now(gated.check(&other)), Ok(false));
}

#[test]
fn a_failed_call_hands_its_error_back() {
	let ledger = paired_ledger();
	let open = Phone { stuck: false };
	let kill_switch = KillSwitch::isolated(&ledger, &open);
	let server = Server::default();
	let gated = GatedServer::new(&server, &kill_switch);
	let record = Record {
		p256dh: P256DH.to_owned(),
		credential: Credential::AppKey("q83vEjRWeJCrze8SNFZ4kA".to_owned()),
	};
	assert_eq!(
		ready_now(gated.lookup(&record)).err(),
		Some(Gated::Failed(PushError::Transient(Transient::Network)))
	);
}

#[test]
fn a_lookup_answered_names_the_keys_the_server_answered_under() {
	let ledger = paired_ledger();
	let open = Phone { stuck: false };
	let kill_switch = KillSwitch::isolated(&ledger, &open);
	let server = Server::default();
	let gated = GatedServer::new(&server, &kill_switch);

	let answered = ready_now(gated.lookup_answered(&Record {
		p256dh: P256DH.to_owned(),
		credential: Credential::Auth("BTBZMqHH6r4Tts7J_aSIgg".to_owned()),
	}))
	.unwrap();

	assert_eq!(answered.keys, Some(server_keys()));
	assert_eq!(
		answered.outcome,
		Err(PushError::Transient(Transient::Network))
	);
}
