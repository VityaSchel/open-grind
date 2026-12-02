use std::cell::Cell;
use std::collections::BTreeSet;
use std::future::Future;
use std::pin::pin;
use std::sync::Mutex;

use super::{
	Registrar, RelayAnswer, RelayOutcome, Settling, TokenRegistry,
	PROMPT_LIMIT_MS,
};
use crate::lane::GrindrLane;
use crate::ledger::LANDING_SECONDS;
use crate::ledger::{Edit, Ledger, RelayBreak, Store, Unwritten};
use crate::stop::{KillSwitch, Shutdown, Stop, StopRetry};
use crate::test_support::{
	poll_once, ready_now, record, set, FakeGrindr, HeldGrindr, MemoryStore,
	Pairing, PairingBench, Settled, NOW, OTHER_PROFILE, PROFILE,
};

fn registrar(
	bench: &PairingBench,
) -> Registrar<'_, MemoryStore, FakeGrindr, Settled> {
	bench.registrar()
}

fn register(bench: &PairingBench) -> RelayOutcome {
	ready_now(registrar(bench).register())
}

fn unregister_all(bench: &PairingBench) -> RelayOutcome {
	ready_now(registrar(bench).unregister_all())
}

fn delete_orphans(bench: &PairingBench) -> RelayOutcome {
	ready_now(registrar(bench).delete_orphans())
}

fn orphan_tokens(bench: &PairingBench) -> Option<BTreeSet<String>> {
	bench.ledger.orphans().map(|orphans| orphans.tokens)
}

#[test]
fn forgetting_the_pairing_keeps_the_tokens_grindr_did_not_delete() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:t0");
	ledger.record_registered("id:t0").unwrap();
	bench.pair_token("relay-b", "id:t1");
	ledger.record_registered("id:t1").unwrap();
	bench.grindr.answer_unregisters(|_| RelayAnswer::Retryable);
	assert_eq!(unregister_all(&bench), RelayOutcome::Failed);
	assert!(ledger.forget(None).unwrap());
	assert!(!ledger.paired());
	assert_eq!(ledger.every_token(), set(&[]));
	let orphans = ledger.orphans().unwrap();
	assert_eq!(orphans.profile_id, PROFILE);
	assert_eq!(orphans.tokens, set(&["id:t0", "id:t1"]));
}

#[test]
fn forgetting_the_pairing_after_every_delete_succeeded_leaves_only_the_record_to_unenroll(
) {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:t0");
	ledger.record_registered("id:t0").unwrap();
	assert_eq!(unregister_all(&bench), RelayOutcome::Done);
	assert!(ledger.forget(None).unwrap());
	assert_eq!(ledger.orphans(), None);
	assert_eq!(ledger.orphaned_records(), [record()].into());
	assert_eq!(bench.keys(), set(&["orphaned_records"]));
}

#[test]
fn a_current_token_grindr_deleted_is_neither_deleted_again_nor_orphaned() {
	let bench = PairingBench::new();
	bench.pair_token("relay-a", "id:t0");
	assert_eq!(unregister_all(&bench), RelayOutcome::Done);
	assert_eq!(unregister_all(&bench), RelayOutcome::Done);
	assert_eq!(
		bench.grindr.calls(),
		[format!("unregister id:t0 {PROFILE}")]
	);
	assert_eq!(bench.ledger.fcm_token().as_deref(), Some("id:t0"));
	bench.ledger.forget(None).unwrap();
	assert_eq!(bench.ledger.orphans(), None);
}

#[test]
fn a_registration_attempt_makes_a_deleted_token_count_as_undeleted_again() {
	let bench = PairingBench::new();
	bench.pair_token("relay-a", "id:t0");
	unregister_all(&bench);
	bench.grindr.answer_registers(|_| RelayAnswer::Retryable);
	assert_eq!(register(&bench), RelayOutcome::Failed);
	assert!(bench.ledger.forget(None).unwrap());
	assert_eq!(orphan_tokens(&bench), Some(set(&["id:t0"])));
}

#[test]
fn a_resync_with_a_new_token_is_undeleted_even_after_the_old_token_was_deleted()
{
	let bench = PairingBench::new();
	bench.pair_token("relay-a", "id:t0");
	unregister_all(&bench);
	bench
		.ledger
		.accept_resync("relay-a", NOW + 10, "id:t1")
		.unwrap();
	assert_eq!(bench.ledger.every_token(), set(&["id:t1"]));
}

#[test]
fn forgetting_without_any_relay_state_writes_nothing() {
	let bench = PairingBench::new();
	assert!(!bench.ledger.forget(None).unwrap());
	assert_eq!(bench.writes(), 0);
	assert_eq!(unregister_all(&bench), RelayOutcome::Done);
	assert!(bench.grindr.calls().is_empty());
	assert_eq!(bench.writes(), 0);
}

#[test]
fn deleting_orphans_drops_each_deleted_token_and_keeps_the_retryable_ones() {
	let bench = PairingBench::new();
	bench.pair_token("relay-a", "id:t0");
	bench.pair_token("relay-b", "id:t1");
	bench.ledger.forget(None).unwrap();
	bench.grindr.answer_unregisters(|token| {
		if token == "id:t0" {
			RelayAnswer::Accepted
		} else {
			RelayAnswer::Retryable
		}
	});
	assert_eq!(delete_orphans(&bench), RelayOutcome::Failed);
	assert_eq!(orphan_tokens(&bench), Some(set(&["id:t1"])));
	bench.grindr.answer_unregisters(|_| RelayAnswer::Accepted);
	assert_eq!(delete_orphans(&bench), RelayOutcome::Done);
	assert_eq!(bench.ledger.orphans(), None);
	assert_eq!(bench.keys(), set(&["orphaned_records"]));
}

#[test]
fn orphans_are_deleted_under_the_profile_that_registered_them() {
	let bench = PairingBench::new();
	bench.pair(Pairing {
		token: "id:t0",
		profile_id: OTHER_PROFILE,
		..Pairing::default()
	});
	bench.ledger.forget(None).unwrap();
	delete_orphans(&bench);
	assert_eq!(
		bench.grindr.calls(),
		[format!("unregister id:t0 {OTHER_PROFILE}")]
	);
}

#[test]
fn an_orphan_answer_for_another_account_drops_the_whole_set_and_breaks_no_pairing(
) {
	let bench = PairingBench::new();
	bench.pair_token("relay-a", "id:t0");
	bench.pair_token("relay-b", "id:t1");
	bench.ledger.forget(None).unwrap();
	bench.pair_token("relay-a", "id:t2");
	bench
		.grindr
		.answer_unregisters(|_| RelayAnswer::AccountChanged);
	assert_eq!(delete_orphans(&bench), RelayOutcome::Done);
	assert_eq!(bench.ledger.orphans(), None);
	assert_eq!(bench.ledger.broken(), None);
	assert_eq!(bench.grindr.calls().len(), 1);
}

#[test]
fn unregistering_also_deletes_orphans_and_reports_the_ones_left() {
	let bench = PairingBench::new();
	bench.pair_token("relay-a", "id:t0");
	bench.ledger.forget(None).unwrap();
	bench.grindr.answer_unregisters(|_| RelayAnswer::Retryable);
	assert_eq!(unregister_all(&bench), RelayOutcome::Failed);
	assert_eq!(orphan_tokens(&bench), Some(set(&["id:t0"])));
	bench.grindr.answer_unregisters(|_| RelayAnswer::Accepted);
	assert_eq!(unregister_all(&bench), RelayOutcome::Done);
	assert_eq!(bench.ledger.orphans(), None);
}

#[test]
fn an_orphan_left_by_a_failed_delete_fails_unregistering_even_when_the_pairing_tokens_went(
) {
	let bench = PairingBench::new();
	bench.pair_token("relay-a", "id:t0");
	bench.ledger.forget(None).unwrap();
	bench.pair_token("relay-b", "id:t1");
	bench.grindr.answer_unregisters(|token| {
		if token == "id:t0" {
			RelayAnswer::Retryable
		} else {
			RelayAnswer::Accepted
		}
	});
	assert_eq!(unregister_all(&bench), RelayOutcome::Failed);
	assert_eq!(bench.ledger.every_token(), set(&[]));
}

#[test]
fn registering_deletes_orphans_first_and_keeps_a_token_it_registers_again() {
	let bench = PairingBench::new();
	bench.pair_token("relay-a", "id:t1");
	bench.ledger.forget(None).unwrap();
	bench.pair_token("relay-b", "id:t1");
	bench.grindr.answer_unregisters(|_| RelayAnswer::Retryable);
	assert_eq!(register(&bench), RelayOutcome::Done);
	assert_eq!(
		bench.grindr.calls(),
		[
			format!("unregister id:t1 {PROFILE}"),
			format!("register id:t1 {PROFILE}"),
		]
	);
	assert_eq!(bench.ledger.orphans(), None);
	assert_eq!(bench.ledger.registered(), set(&["id:t1"]));
}

#[test]
fn a_retired_token_grindr_could_not_delete_does_not_fail_registration() {
	let bench = PairingBench::new();
	bench.pair_token("relay-a", "id:t0");
	bench.ledger.record_registered("id:t0").unwrap();
	bench.pair_token("relay-b", "id:t1");
	bench.grindr.answer_unregisters(|_| RelayAnswer::Retryable);
	assert_eq!(register(&bench), RelayOutcome::Done);
	assert_eq!(bench.ledger.pending_delete(), set(&["id:t0"]));
	assert_eq!(bench.ledger.registered(), set(&["id:t1"]));
}

#[test]
fn an_account_change_while_deleting_breaks_the_pairing_it_was_deleting_for() {
	let bench = PairingBench::new();
	bench.pair_token("relay-a", "id:t0");
	bench
		.grindr
		.answer_unregisters(|_| RelayAnswer::AccountChanged);
	assert_eq!(unregister_all(&bench), RelayOutcome::AccountChanged);
	assert_eq!(bench.ledger.broken(), Some(RelayBreak::AccountChanged));
}

#[test]
fn an_account_change_while_registering_breaks_the_pairing() {
	let bench = PairingBench::new();
	bench.pair_token("relay-a", "id:t0");
	bench
		.grindr
		.answer_registers(|_| RelayAnswer::AccountChanged);
	assert_eq!(register(&bench), RelayOutcome::AccountChanged);
	assert_eq!(bench.ledger.broken(), Some(RelayBreak::AccountChanged));
}

#[test]
fn an_account_change_while_deleting_retired_tokens_after_registering_is_reported(
) {
	let bench = PairingBench::new();
	bench.pair_token("relay-a", "id:t0");
	bench.ledger.record_registered("id:t0").unwrap();
	bench.pair_token("relay-b", "id:t1");
	bench
		.grindr
		.answer_unregisters(|_| RelayAnswer::AccountChanged);
	assert_eq!(register(&bench), RelayOutcome::AccountChanged);
	assert_eq!(bench.ledger.broken(), Some(RelayBreak::AccountChanged));
	assert_eq!(bench.ledger.registered(), set(&["id:t1"]));
}

#[test]
fn registering_after_the_retired_tokens_went_leaves_only_the_current_one() {
	let bench = PairingBench::new();
	bench.pair_token("relay-a", "id:t0");
	bench.ledger.record_registered("id:t0").unwrap();
	bench.pair_token("relay-b", "id:t1");
	assert_eq!(register(&bench), RelayOutcome::Done);
	assert_eq!(
		bench.grindr.calls(),
		[
			format!("register id:t1 {PROFILE}"),
			format!("unregister id:t0 {PROFILE}"),
		]
	);
	assert_eq!(bench.ledger.every_token(), set(&["id:t1"]));
}

struct SharedStore(Mutex<MemoryStore>);

impl Store for SharedStore {
	fn keys(&self) -> BTreeSet<String> {
		self.0.lock().unwrap().keys()
	}

	fn string(&self, key: &str) -> Option<String> {
		self.0.lock().unwrap().string(key)
	}

	fn long(&self, key: &str) -> Option<i64> {
		self.0.lock().unwrap().long(key)
	}

	fn strings(&self, key: &str) -> BTreeSet<String> {
		self.0.lock().unwrap().strings(key)
	}

	fn contains(&self, key: &str) -> bool {
		self.0.lock().unwrap().contains(key)
	}

	fn edit(&self, edits: Vec<Edit>) -> Result<(), Unwritten> {
		self.0.lock().unwrap().edit(edits)
	}
}

struct AcceptingRegistry;

impl TokenRegistry for AcceptingRegistry {
	async fn register(&self, _token: &str, _profile_id: &str) -> RelayAnswer {
		RelayAnswer::Accepted
	}

	async fn unregister(&self, _token: &str, _profile_id: &str) -> RelayAnswer {
		RelayAnswer::Accepted
	}

	async fn unregister_within(
		&self,
		_token: &str,
		_profile_id: &str,
		_limit_ms: i64,
	) -> Option<RelayAnswer> {
		Some(RelayAnswer::Accepted)
	}
}

fn spawnable<F: Future + Send>(future: F) -> F {
	future
}

#[test]
fn registrar_futures_can_move_across_threads_over_a_thread_safe_store() {
	let ledger =
		Ledger::new(SharedStore(Mutex::new(MemoryStore::default())), || NOW);
	let registry = AcceptingRegistry;
	let lane = GrindrLane::new();
	let registrar = Registrar::in_lane(&ledger, &registry, &Settled, &lane);
	assert_eq!(
		ready_now(spawnable(registrar.register())),
		RelayOutcome::Unpaired
	);
	assert_eq!(
		ready_now(spawnable(registrar.unregister_all())),
		RelayOutcome::Done
	);
	assert_eq!(
		ready_now(spawnable(registrar.delete_orphans())),
		RelayOutcome::Done
	);
}

#[test]
fn nothing_is_registered_without_a_working_pairing() {
	let bench = PairingBench::new();
	assert_eq!(register(&bench), RelayOutcome::Unpaired);
	bench.pair(Pairing {
		key: "04ff",
		..Pairing::default()
	});
	assert_eq!(register(&bench), RelayOutcome::Unpaired);
	bench.pair_instance("relay-a");
	bench
		.ledger
		.mark_broken(RelayBreak::EndpointChanged, "relay-a", None)
		.unwrap();
	assert_eq!(register(&bench), RelayOutcome::Unpaired);
	assert!(bench.grindr.calls().is_empty());
}

#[test]
fn a_pairing_still_waiting_for_its_token_registers_nothing_yet() {
	let bench = PairingBench::new();
	bench.pair_waiting(Pairing::default());
	assert_eq!(register(&bench), RelayOutcome::Done);
	assert!(bench.grindr.calls().is_empty());
}

#[test]
fn the_new_token_is_registered_before_the_old_one_is_deleted() {
	let bench = PairingBench::new();
	bench.pair_token("relay-a", "id:old");
	bench.ledger.record_registered("id:old").unwrap();
	let target = bench.ledger.target().unwrap();
	assert!(bench.ledger.adopt_token(&target, "id:new").unwrap());
	assert!(bench.grindr.calls().is_empty());
	assert_eq!(bench.ledger.pending_delete(), set(&["id:old"]));
	assert_eq!(register(&bench), RelayOutcome::Done);
	assert_eq!(
		bench.grindr.calls(),
		[
			format!("register id:new {PROFILE}"),
			format!("unregister id:old {PROFILE}")
		]
	);
}

#[test]
fn a_registration_grindr_refuses_to_take_deletes_nothing() {
	for refusal in [RelayAnswer::AccountChanged, RelayAnswer::Retryable] {
		let bench = PairingBench::new();
		bench.pair_token("relay-a", "id:old");
		bench.ledger.record_registered("id:old").unwrap();
		let target = bench.ledger.target().unwrap();
		bench.ledger.adopt_token(&target, "id:new").unwrap();
		bench.grindr.answer_registers(move |_| refusal);
		register(&bench);
		assert_eq!(
			bench.grindr.calls(),
			[format!("register id:new {PROFILE}")]
		);
		assert_eq!(bench.ledger.every_token(), set(&["id:old", "id:new"]));
	}
}

const STOPPED: &str = "id:stopped";
const PAIRED: &str = "id:paired";
const OTHER: &str = "id:other";
const OTHER_OLD: &str = "id:other-old";
const SHARED: &str = "id:shared";

fn stopped(bench: &PairingBench, token: &str, stop: Stop) {
	bench.pair(Pairing {
		token,
		..Pairing::default()
	});
	bench.ledger.record_registered(token).unwrap();
	bench.ledger.forget(Some(stop)).unwrap();
}

#[test]
fn signing_out_deletes_a_stopped_token_first_although_nothing_is_paired_any_more(
) {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let bench = PairingBench::new();
		stopped(&bench, STOPPED, stop);
		assert_eq!(bench.ledger.instance(), None, "{stop:?}");
		assert_eq!(
			ready_now(bench.registrar().tear_down(PROFILE)),
			RelayOutcome::Done,
			"{stop:?}"
		);
		assert_eq!(
			bench.grindr.calls(),
			[format!("unregister {STOPPED} {PROFILE}")],
			"{stop:?}"
		);
		bench.ledger.drop_orphans(None).unwrap();
		assert!(bench.dropped().is_empty(), "{stop:?}");
	}
}

#[test]
fn a_stopped_token_goes_before_the_tokens_of_a_pairing_made_since() {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let bench = PairingBench::new();
		stopped(&bench, STOPPED, stop);
		bench.pair(Pairing {
			token: PAIRED,
			..Pairing::default()
		});
		bench.ledger.record_registered(PAIRED).unwrap();
		assert_eq!(
			ready_now(bench.registrar().tear_down(PROFILE)),
			RelayOutcome::Done,
			"{stop:?}"
		);
		assert_eq!(
			bench.grindr.calls(),
			[
				format!("unregister {STOPPED} {PROFILE}"),
				format!("unregister {PAIRED} {PROFILE}"),
			],
			"{stop:?}"
		);
	}
}

struct Unsettled;

impl Settling for Unsettled {
	fn settled(&self) -> bool {
		false
	}
}

#[test]
fn deletes_reach_grindr_while_a_stop_is_unfinished_and_registrations_do_not() {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let bench = PairingBench::new();
		stopped(&bench, STOPPED, stop);
		bench.pair(Pairing {
			token: PAIRED,
			..Pairing::default()
		});
		bench.ledger.record_registered(PAIRED).unwrap();
		let registrar = Registrar::in_lane(
			&bench.ledger,
			&bench.grindr,
			&Unsettled,
			&bench.lane,
		);
		assert_eq!(
			ready_now(registrar.register()),
			RelayOutcome::Failed,
			"{stop:?}"
		);
		assert!(bench.grindr.calls().is_empty(), "{stop:?}");
		assert_eq!(
			ready_now(registrar.delete_orphans_promptly(&|| 0)),
			RelayOutcome::Done,
			"{stop:?}"
		);
		assert_eq!(
			ready_now(registrar.tear_down(PROFILE)),
			RelayOutcome::Done,
			"{stop:?}"
		);
		assert_eq!(
			bench.grindr.calls(),
			[
				format!("unregister {STOPPED} {PROFILE}"),
				format!("unregister {PAIRED} {PROFILE}"),
			],
			"{stop:?}"
		);
	}
}

#[test]
fn signing_out_offline_drops_the_token_and_says_how_many_stay_at_grindr() {
	let bench = PairingBench::new();
	stopped(&bench, STOPPED, Stop::Unverified);
	bench.grindr.answer_unregisters(|_| RelayAnswer::Retryable);
	assert_eq!(
		ready_now(bench.registrar().tear_down(PROFILE)),
		RelayOutcome::Failed
	);
	assert_eq!(orphan_tokens(&bench), Some(set(&[STOPPED])));
	bench.ledger.drop_orphans(None).unwrap();
	assert_eq!(bench.ledger.orphans(), None);
	assert_eq!(bench.keys(), set(&["stop"]));
	assert_eq!(bench.dropped(), [1]);
}

#[test]
fn a_session_lost_before_signing_out_counts_the_tokens_it_leaves_at_grindr() {
	type Deletion = fn(&PairingBench) -> RelayOutcome;
	let deletions: [Deletion; 3] = [
		|bench| ready_now(bench.registrar().unregister_all()),
		|bench| ready_now(bench.registrar().delete_orphans()),
		|bench| ready_now(bench.registrar().delete_orphans_promptly(&|| 0)),
	];
	for deletion in deletions {
		let bench = PairingBench::new();
		stopped(&bench, STOPPED, Stop::Unverified);
		stopped(&bench, PAIRED, Stop::Outdated);
		bench
			.grindr
			.answer_unregisters(|_| RelayAnswer::AccountChanged);
		assert_eq!(deletion(&bench), RelayOutcome::Done);
		assert_eq!(bench.ledger.orphans(), None);
		assert_eq!(bench.dropped(), [2]);
	}
}

#[test]
fn forgetting_another_accounts_pairing_counts_the_orphans_it_replaces() {
	let bench = PairingBench::new();
	stopped(&bench, STOPPED, Stop::Unverified);
	bench.pair(Pairing {
		token: OTHER,
		profile_id: OTHER_PROFILE,
		..Pairing::default()
	});
	bench.ledger.record_registered(OTHER).unwrap();
	bench.ledger.forget(None).unwrap();
	assert_eq!(bench.dropped(), [1]);
	let orphans = bench.ledger.orphans().unwrap();
	assert_eq!(orphans.profile_id, OTHER_PROFILE);
	assert_eq!(orphans.tokens, set(&[OTHER]));
}

#[test]
fn forgetting_the_same_accounts_pairing_keeps_its_earlier_orphans() {
	let bench = PairingBench::new();
	stopped(&bench, STOPPED, Stop::Unverified);
	bench.pair(Pairing {
		token: PAIRED,
		..Pairing::default()
	});
	bench.ledger.record_registered(PAIRED).unwrap();
	bench.ledger.forget(None).unwrap();
	assert!(bench.dropped().is_empty());
	assert_eq!(orphan_tokens(&bench), Some(set(&[STOPPED, PAIRED])));
}

#[test]
fn nothing_is_registered_once_a_pairing_is_being_torn_down() {
	let bench = PairingBench::new();
	bench.pair(Pairing {
		token: PAIRED,
		..Pairing::default()
	});
	bench.ledger.record_registered(PAIRED).unwrap();
	bench.ledger.retire().unwrap();
	assert_eq!(
		ready_now(bench.registrar().tear_down(PROFILE)),
		RelayOutcome::Done
	);
	bench
		.ledger
		.accept_resync("relay-a", NOW + 1, OTHER)
		.unwrap();
	assert_eq!(register(&bench), RelayOutcome::Done);
	assert_eq!(
		bench.grindr.calls(),
		[format!("unregister {PAIRED} {PROFILE}")]
	);
}

#[test]
fn work_already_queued_does_not_hold_sign_out_up_and_the_late_teardown_never_touches_the_next_account(
) {
	let bench = PairingBench::new();
	bench.pair(Pairing {
		token: PAIRED,
		..Pairing::default()
	});
	bench.ledger.record_registered(PAIRED).unwrap();
	let registrar = bench.registrar();
	let late = registrar.tear_down(PROFILE);

	bench.ledger.forget(None).unwrap();
	bench.ledger.drop_orphans(None).unwrap();
	bench.pair(Pairing {
		token: OTHER,
		profile_id: OTHER_PROFILE,
		..Pairing::default()
	});
	bench.ledger.record_registered(OTHER).unwrap();

	ready_now(late);
	assert!(bench.grindr.calls().is_empty());
	assert_eq!(bench.ledger.registered(), set(&[OTHER]));
	assert_eq!(bench.ledger.broken(), None);
}

struct Held {
	ledger: Ledger<MemoryStore>,
	grindr: HeldGrindr,
	lane: GrindrLane,
	clock: std::sync::Arc<std::sync::atomic::AtomicI64>,
}

impl Held {
	fn new() -> Held {
		let clock = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(NOW));
		let ticking = std::sync::Arc::clone(&clock);
		Held {
			ledger: Ledger::new(MemoryStore::default(), move || {
				ticking.load(std::sync::atomic::Ordering::SeqCst)
			}),
			grindr: HeldGrindr::default(),
			lane: GrindrLane::new(),
			clock,
		}
	}

	fn advance(&self, seconds: i64) {
		self.clock
			.fetch_add(seconds, std::sync::atomic::Ordering::SeqCst);
	}

	fn pair(&self, token: &str, profile_id: &str) {
		let bench_pairing = Pairing {
			token,
			profile_id,
			..Pairing::default()
		};
		self.ledger
			.commit(&crate::ledger::RelayCommitment {
				instance: bench_pairing.instance.to_owned(),
				relay_key_hex: bench_pairing.key.to_owned(),
				profile_id: profile_id.to_owned(),
				fcm_token: Some(token.to_owned()),
				to: None,
				p256dh: crate::test_support::P256DH.to_owned(),
				credential: crate::credential::Credential::Auth(
					crate::test_support::AUTH_SECRET.to_owned(),
				),
				resync_ts: NOW,
			})
			.unwrap();
	}

	fn registrar(&self) -> Registrar<'_, MemoryStore, HeldGrindr, Settled> {
		Registrar::in_lane(&self.ledger, &self.grindr, &Settled, &self.lane)
	}

	fn hold_registers(&self) {
		*self.grindr.hold_registers.lock().unwrap() = true;
	}

	fn hold_unregisters(&self) {
		*self.grindr.hold_unregisters.lock().unwrap() = true;
	}

	fn answer_unregisters(&self, answer: RelayAnswer) {
		*self.grindr.hold_unregisters.lock().unwrap() = false;
		*self.grindr.unregister_answer.lock().unwrap() = Some(answer);
	}
}

#[test]
fn a_registration_answered_after_another_account_paired_changes_nothing_of_its_pairing(
) {
	for answer in [RelayAnswer::Accepted, RelayAnswer::AccountChanged] {
		let held = Held::new();
		held.hold_registers();
		held.pair(PAIRED, PROFILE);
		let registrar = held.registrar();
		let mut late = pin!(registrar.register());
		assert!(poll_once(late.as_mut()).is_pending());

		held.ledger.forget(None).unwrap();
		held.ledger.drop_orphans(None).unwrap();
		held.pair(OTHER_OLD, OTHER_PROFILE);
		held.ledger.record_registered(OTHER_OLD).unwrap();
		held.ledger
			.accept_resync("relay-a", NOW + 1, OTHER)
			.unwrap();

		held.grindr.release(answer);
		assert!(poll_once(late.as_mut()).is_ready(), "{answer:?}");
		assert_eq!(
			held.grindr.calls(),
			[format!("register {PAIRED}")],
			"{answer:?}"
		);
		assert_eq!(
			held.ledger.pending_delete(),
			set(&[OTHER_OLD]),
			"{answer:?}"
		);
		assert_eq!(held.ledger.broken(), None, "{answer:?}");
	}
}

#[test]
fn a_delete_answered_after_another_account_paired_changes_nothing_of_its_pairing(
) {
	for answer in [RelayAnswer::Accepted, RelayAnswer::AccountChanged] {
		let held = Held::new();
		held.hold_unregisters();
		held.pair(SHARED, PROFILE);
		held.ledger.record_registered(SHARED).unwrap();
		let registrar = held.registrar();
		let mut late = pin!(registrar.unregister_all());
		assert!(poll_once(late.as_mut()).is_pending());

		held.ledger.forget(None).unwrap();
		held.ledger.drop_orphans(None).unwrap();
		held.pair(SHARED, OTHER_PROFILE);
		held.ledger.record_registered(SHARED).unwrap();

		held.grindr.release(answer);
		assert!(poll_once(late.as_mut()).is_ready(), "{answer:?}");
		assert_eq!(held.ledger.registered(), set(&[SHARED]), "{answer:?}");
		assert_eq!(held.ledger.every_token(), set(&[SHARED]), "{answer:?}");
		assert_eq!(held.ledger.broken(), None, "{answer:?}");
	}
}

struct Prompt {
	requested: Cell<bool>,
}

impl Shutdown for Prompt {
	type Failure = ();

	fn abort_setup(&self) -> Result<(), ()> {
		Ok(())
	}

	fn cancel_jobs(&self) -> Result<(), ()> {
		Ok(())
	}

	fn unregister_distributor(&self, _instance: &str) -> Result<(), ()> {
		Ok(())
	}

	fn schedule_orphan_cleanup(&self) -> Result<(), ()> {
		Ok(())
	}

	fn leave_relay(&self) -> Result<(), ()> {
		Ok(())
	}

	fn delete_orphans_promptly(&self) -> Result<(), ()> {
		self.requested.set(true);
		Ok(())
	}

	fn schedule_stop_retry(&self, _retry: StopRetry<()>) {}
}

struct DeletesInLane<'b> {
	bench: &'b PairingBench,
}

impl Shutdown for DeletesInLane<'_> {
	type Failure = ();

	fn abort_setup(&self) -> Result<(), ()> {
		Ok(())
	}

	fn cancel_jobs(&self) -> Result<(), ()> {
		Ok(())
	}

	fn unregister_distributor(&self, _instance: &str) -> Result<(), ()> {
		Ok(())
	}

	fn schedule_orphan_cleanup(&self) -> Result<(), ()> {
		Ok(())
	}

	fn leave_relay(&self) -> Result<(), ()> {
		Ok(())
	}

	fn delete_orphans_promptly(&self) -> Result<(), ()> {
		ready_now(self.bench.registrar().delete_orphans_promptly(&|| 0));
		Ok(())
	}

	fn schedule_stop_retry(&self, _retry: StopRetry<()>) {}
}

fn stop_unfinished(bench: &PairingBench, stop: Stop) {
	bench.pair_token("relay-a", STOPPED);
	bench.ledger.record_registered(STOPPED).unwrap();
	bench.ledger.begin_stop(stop).unwrap();
}

#[test]
fn a_registration_finishes_a_stop_whose_prompt_delete_takes_the_lane_before_it_takes_the_lane(
) {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let bench = PairingBench::new();
		stop_unfinished(&bench, stop);
		let shutdown = DeletesInLane { bench: &bench };
		let kill_switch = KillSwitch::isolated(&bench.ledger, &shutdown);
		let registrar = Registrar::in_lane(
			&bench.ledger,
			&bench.grindr,
			&kill_switch,
			&bench.lane,
		);
		assert_eq!(
			ready_now(registrar.register()),
			RelayOutcome::Unpaired,
			"{stop:?}"
		);
		assert_eq!(
			bench.grindr.calls(),
			[format!("unregister {STOPPED} {PROFILE}")],
			"{stop:?}"
		);
		assert_eq!(bench.ledger.orphans(), None, "{stop:?}");
	}
}

#[test]
fn an_adoption_finishes_a_stop_whose_prompt_delete_takes_the_lane_before_it_takes_the_lane(
) {
	for stop in [Stop::Unverified, Stop::Outdated] {
		let bench = PairingBench::new();
		stop_unfinished(&bench, stop);
		let target = crate::ledger::RelayTarget {
			instance: "relay-a".to_owned(),
			profile_id: PROFILE.to_owned(),
			relay_key: crate::relay_key::RelayKey::from_hex(
				crate::test_support::REFERENCE_PUBLIC,
			)
			.unwrap(),
			enrollment: bench.ledger.enrollment().unwrap(),
		};
		let shutdown = DeletesInLane { bench: &bench };
		let kill_switch = KillSwitch::isolated(&bench.ledger, &shutdown);
		let registrar = Registrar::in_lane(
			&bench.ledger,
			&bench.grindr,
			&kill_switch,
			&bench.lane,
		);
		assert_eq!(
			ready_now(registrar.adopt(&target, OTHER)),
			RelayOutcome::Done,
			"{stop:?}"
		);
		assert_eq!(
			bench.grindr.calls(),
			[format!("unregister {STOPPED} {PROFILE}")],
			"{stop:?}"
		);
	}
}

#[test]
fn every_registrar_made_for_the_app_shares_one_lane() {
	let held = Held::new();
	held.hold_registers();
	held.pair(PAIRED, PROFILE);
	let first = Registrar::new(&held.ledger, &held.grindr, &Settled);
	let mut in_flight = pin!(first.register());
	assert!(poll_once(in_flight.as_mut()).is_pending());

	let second = Registrar::new(&held.ledger, &held.grindr, &Settled);
	let mut waiting = pin!(second.delete_orphans());
	assert!(poll_once(waiting.as_mut()).is_pending());

	held.grindr.release(RelayAnswer::Accepted);
	assert!(poll_once(in_flight.as_mut()).is_ready());
	assert_eq!(
		poll_once(waiting.as_mut()),
		std::task::Poll::Ready(RelayOutcome::Done)
	);
}

#[test]
fn a_prompt_delete_gets_its_twenty_seconds_from_when_it_holds_the_lane() {
	let held = Held::new();
	held.hold_registers();
	held.pair(PAIRED, PROFILE);
	let registrar = held.registrar();
	let mut in_flight = pin!(registrar.register());
	assert!(poll_once(in_flight.as_mut()).is_pending());

	held.ledger.forget(Some(Stop::Unverified)).unwrap();
	let clock = Cell::new(0);
	let now_ms = || clock.get();
	let deleting = held.registrar();
	let mut prompt = pin!(deleting.delete_orphans_promptly(&now_ms));
	assert!(poll_once(prompt.as_mut()).is_pending());
	clock.set(PROMPT_LIMIT_MS * 2);

	held.grindr.release(RelayAnswer::Accepted);
	assert!(poll_once(in_flight.as_mut()).is_ready());
	assert_eq!(
		poll_once(prompt.as_mut()),
		std::task::Poll::Ready(RelayOutcome::Done)
	);
	assert_eq!(
		held.grindr.calls(),
		[format!("register {PAIRED}"), format!("unregister {PAIRED}")]
	);
}

#[test]
fn deleting_orphans_waits_for_a_registration_in_flight_and_then_deletes_its_token(
) {
	let held = Held::new();
	held.hold_registers();
	held.pair(PAIRED, PROFILE);
	let registrar = held.registrar();
	let mut in_flight = pin!(registrar.register());
	assert!(poll_once(in_flight.as_mut()).is_pending());

	held.ledger.forget(Some(Stop::Unverified)).unwrap();
	let deleting = held.registrar();
	let mut delete_orphans = pin!(deleting.delete_orphans());
	assert!(poll_once(delete_orphans.as_mut()).is_pending());
	assert_eq!(held.grindr.calls(), [format!("register {PAIRED}")]);

	held.grindr.release(RelayAnswer::Accepted);
	assert!(poll_once(in_flight.as_mut()).is_ready());
	assert_eq!(
		poll_once(delete_orphans.as_mut()),
		std::task::Poll::Ready(RelayOutcome::Done)
	);
	assert_eq!(
		held.grindr.calls(),
		[format!("register {PAIRED}"), format!("unregister {PAIRED}")]
	);
	assert!(held.grindr.live().is_empty());
	assert_eq!(held.ledger.orphans(), None);
}

#[test]
fn a_registration_in_flight_when_fast_mode_stops_cannot_land_after_the_delete()
{
	for stop in [Stop::Unverified, Stop::Outdated] {
		let held = Held::new();
		held.hold_registers();
		held.pair(PAIRED, PROFILE);
		let registrar = held.registrar();
		let mut in_flight = pin!(registrar.register());
		assert!(poll_once(in_flight.as_mut()).is_pending());

		let prompt = Prompt {
			requested: Cell::new(false),
		};
		let kill_switch = KillSwitch::isolated(&held.ledger, &prompt);
		kill_switch.fire_on(stop);
		assert_eq!(held.ledger.instance(), None, "{stop:?}");
		assert!(!kill_switch.unfinished(), "{stop:?}");
		assert!(prompt.requested.get(), "{stop:?}");
		let deleting_registrar = held.registrar();
		let mut deleting =
			pin!(deleting_registrar.delete_orphans_promptly(&|| 0));
		assert!(poll_once(deleting.as_mut()).is_pending(), "{stop:?}");
		assert_eq!(
			held.grindr.calls(),
			[format!("register {PAIRED}")],
			"{stop:?}"
		);

		held.grindr.release(RelayAnswer::Accepted);
		assert!(poll_once(in_flight.as_mut()).is_ready(), "{stop:?}");
		assert_eq!(
			poll_once(deleting.as_mut()),
			std::task::Poll::Ready(RelayOutcome::Done),
			"{stop:?}"
		);
		assert_eq!(
			held.grindr.calls(),
			[format!("register {PAIRED}"), format!("unregister {PAIRED}")],
			"{stop:?}"
		);
		assert!(held.grindr.live().is_empty(), "{stop:?}");
		assert_eq!(held.ledger.orphans(), None, "{stop:?}");
	}
}

#[test]
fn a_sign_out_waits_for_a_registration_in_flight_and_then_deletes_its_token() {
	let held = Held::new();
	held.hold_registers();
	held.pair(PAIRED, PROFILE);
	let registrar = held.registrar();
	let mut in_flight = pin!(registrar.register());
	assert!(poll_once(in_flight.as_mut()).is_pending());

	held.ledger.retire().unwrap();
	let tearing = held.registrar();
	let mut tear_down = pin!(tearing.tear_down(PROFILE));
	assert!(poll_once(tear_down.as_mut()).is_pending());
	assert_eq!(held.grindr.calls(), [format!("register {PAIRED}")]);

	held.grindr.release(RelayAnswer::Accepted);
	assert!(poll_once(in_flight.as_mut()).is_ready());
	assert_eq!(
		poll_once(tear_down.as_mut()),
		std::task::Poll::Ready(RelayOutcome::Done)
	);
	held.ledger.forget(None).unwrap();
	assert_eq!(
		held.grindr.calls(),
		[format!("register {PAIRED}"), format!("unregister {PAIRED}")]
	);
	assert!(held.grindr.live().is_empty());
	assert_eq!(held.ledger.orphans(), None);
}

#[test]
fn unregistering_everything_waits_for_a_registration_in_flight_and_then_deletes_its_token(
) {
	let held = Held::new();
	held.hold_registers();
	held.pair(PAIRED, PROFILE);
	let registrar = held.registrar();
	let mut in_flight = pin!(registrar.register());
	assert!(poll_once(in_flight.as_mut()).is_pending());

	let unregistering = held.registrar();
	let mut unregister_all = pin!(unregistering.unregister_all());
	assert!(poll_once(unregister_all.as_mut()).is_pending());
	assert_eq!(held.grindr.calls(), [format!("register {PAIRED}")]);

	held.grindr.release(RelayAnswer::Accepted);
	assert!(poll_once(in_flight.as_mut()).is_ready());
	assert_eq!(
		poll_once(unregister_all.as_mut()),
		std::task::Poll::Ready(RelayOutcome::Done)
	);
	assert_eq!(
		held.grindr.calls(),
		[format!("register {PAIRED}"), format!("unregister {PAIRED}")]
	);
	assert!(held.grindr.live().is_empty());
}

#[test]
fn adopting_a_rotated_token_waits_for_a_registration_in_flight() {
	let held = Held::new();
	held.hold_registers();
	held.pair(PAIRED, PROFILE);
	let target = held.ledger.target().unwrap();
	let registrar = held.registrar();
	let mut in_flight = pin!(registrar.register());
	assert!(poll_once(in_flight.as_mut()).is_pending());

	let adopting = held.registrar();
	let mut adopt = pin!(adopting.adopt(&target, OTHER));
	assert!(poll_once(adopt.as_mut()).is_pending());
	assert_eq!(held.grindr.calls(), [format!("register {PAIRED}")]);

	held.grindr.release(RelayAnswer::Accepted);
	assert!(poll_once(in_flight.as_mut()).is_ready());
	assert!(poll_once(adopt.as_mut()).is_pending());
	assert_eq!(
		held.grindr.calls(),
		[format!("register {PAIRED}"), format!("register {OTHER}")]
	);

	held.grindr.release(RelayAnswer::Accepted);
	assert_eq!(
		poll_once(adopt.as_mut()),
		std::task::Poll::Ready(RelayOutcome::Done)
	);
	assert_eq!(held.grindr.live(), set(&[OTHER]));
}

#[test]
fn a_registration_cancelled_mid_call_keeps_its_token_from_deletion_until_it_can_no_longer_land(
) {
	let held = Held::new();
	held.hold_registers();
	held.pair(PAIRED, PROFILE);
	let registrar = held.registrar();
	let mut cancelled = Box::pin(registrar.register());
	assert!(poll_once(cancelled.as_mut()).is_pending());
	held.ledger.forget(Some(Stop::Unverified)).unwrap();
	drop(cancelled);

	assert_eq!(
		ready_now(held.registrar().delete_orphans()),
		RelayOutcome::Failed
	);
	assert_eq!(held.grindr.calls(), [format!("register {PAIRED}")]);
	assert_eq!(
		held.ledger.orphans().map(|orphans| orphans.tokens),
		Some(set(&[PAIRED]))
	);

	held.grindr.release(RelayAnswer::Accepted);
	assert_eq!(LANDING_SECONDS, 10 * 60);
	held.advance(LANDING_SECONDS - 1);
	assert_eq!(
		ready_now(held.registrar().delete_orphans()),
		RelayOutcome::Failed
	);
	held.advance(1);
	assert_eq!(
		ready_now(held.registrar().delete_orphans()),
		RelayOutcome::Done
	);
	assert!(held.grindr.live().is_empty());
	assert_eq!(held.ledger.orphans(), None);
}

#[test]
fn a_clock_set_back_past_the_landing_window_frees_a_cancelled_token_for_deletion(
) {
	let held = Held::new();
	held.hold_registers();
	held.pair(PAIRED, PROFILE);
	let registrar = held.registrar();
	let mut cancelled = Box::pin(registrar.register());
	assert!(poll_once(cancelled.as_mut()).is_pending());
	held.ledger.forget(Some(Stop::Unverified)).unwrap();
	drop(cancelled);
	held.grindr.release(RelayAnswer::Accepted);

	held.advance(-24 * 60 * 60);
	assert_eq!(
		ready_now(held.registrar().delete_orphans()),
		RelayOutcome::Done
	);
	assert!(held.grindr.live().is_empty());
	assert_eq!(held.ledger.orphans(), None);
}

#[test]
fn a_sign_out_right_after_a_cancelled_registration_leaves_its_token_until_it_can_no_longer_land(
) {
	let held = Held::new();
	held.hold_registers();
	held.pair(PAIRED, PROFILE);
	let registrar = held.registrar();
	let mut cancelled = Box::pin(registrar.register());
	assert!(poll_once(cancelled.as_mut()).is_pending());
	drop(cancelled);

	assert_eq!(
		ready_now(held.registrar().tear_down(PROFILE)),
		RelayOutcome::Failed
	);
	assert_eq!(held.grindr.calls(), [format!("register {PAIRED}")]);

	held.grindr.release(RelayAnswer::Accepted);
	held.advance(LANDING_SECONDS);
	assert_eq!(
		ready_now(held.registrar().tear_down(PROFILE)),
		RelayOutcome::Done
	);
	assert!(held.grindr.live().is_empty());
}

#[test]
fn a_delete_in_flight_leaves_a_token_paired_again_meanwhile_to_its_new_pairing()
{
	let held = Held::new();
	held.pair(PAIRED, PROFILE);
	held.ledger.record_registered(PAIRED).unwrap();
	held.ledger.forget(Some(Stop::Unverified)).unwrap();
	held.hold_unregisters();
	let registrar = held.registrar();
	let mut deleting = pin!(registrar.delete_orphans());
	assert!(poll_once(deleting.as_mut()).is_pending());

	held.pair(PAIRED, PROFILE);
	held.answer_unregisters(RelayAnswer::Accepted);
	held.grindr.release(RelayAnswer::Accepted);
	assert!(poll_once(deleting.as_mut()).is_ready());
	assert!(held.ledger.registration_due());
	assert_eq!(ready_now(held.registrar().register()), RelayOutcome::Done);
	assert_eq!(held.grindr.live(), [PAIRED.to_owned()].into());
}

#[test]
fn every_token_shares_one_limit_and_none_is_tried_once_it_is_over() {
	let bench = PairingBench::new();
	stopped(&bench, "id:t1", Stop::Unverified);
	stopped(&bench, "id:t2", Stop::Unverified);
	let clock = std::rc::Rc::new(Cell::new(0));
	let ticking = std::rc::Rc::clone(&clock);
	bench.grindr.answer_unregisters(move |_| {
		ticking.set(ticking.get() + PROMPT_LIMIT_MS);
		RelayAnswer::Accepted
	});
	let now = || clock.get();
	assert_eq!(
		ready_now(bench.registrar().delete_orphans_promptly(&now)),
		RelayOutcome::Failed
	);
	assert_eq!(bench.grindr.calls().len(), 1);
	assert_eq!(orphan_tokens(&bench).map(|tokens| tokens.len()), Some(1));
}

#[test]
fn a_prompt_delete_gives_every_token_what_is_left_of_twenty_seconds() {
	assert_eq!(PROMPT_LIMIT_MS, 20_000);
	let bench = PairingBench::new();
	stopped(&bench, "id:t1", Stop::Unverified);
	stopped(&bench, "id:t2", Stop::Unverified);
	let clock = std::rc::Rc::new(Cell::new(1_000));
	let ticking = std::rc::Rc::clone(&clock);
	bench.grindr.answer_unregisters(move |_| {
		ticking.set(ticking.get() + 19_999);
		RelayAnswer::Accepted
	});
	let now = || clock.get();
	assert_eq!(
		ready_now(bench.registrar().delete_orphans_promptly(&now)),
		RelayOutcome::Done
	);
	assert_eq!(*bench.grindr.limits.borrow(), [20_000, 1]);
	assert_eq!(bench.ledger.orphans(), None);
}

#[test]
fn a_delete_grindr_accepts_clears_the_orphan_and_leaves_the_job_nothing_to_do()
{
	let bench = PairingBench::new();
	stopped(&bench, "id:t1", Stop::Unverified);
	stopped(&bench, "id:t2", Stop::Unverified);
	assert_eq!(
		ready_now(bench.registrar().delete_orphans_promptly(&|| 0)),
		RelayOutcome::Done
	);
	assert_eq!(bench.ledger.orphans(), None);
	bench.grindr.clear();
	assert_eq!(delete_orphans(&bench), RelayOutcome::Done);
	assert!(bench.grindr.calls().is_empty());
}

#[test]
fn a_delete_that_fails_is_left_for_the_job() {
	let bench = PairingBench::new();
	stopped(&bench, "id:t1", Stop::Unverified);
	bench.grindr.answer_unregisters(|_| RelayAnswer::Retryable);
	assert_eq!(
		ready_now(bench.registrar().delete_orphans_promptly(&|| 0)),
		RelayOutcome::Failed
	);
	assert_eq!(orphan_tokens(&bench), Some(set(&["id:t1"])));
	bench.grindr.answer_unregisters(|_| RelayAnswer::Accepted);
	assert_eq!(delete_orphans(&bench), RelayOutcome::Done);
	assert_eq!(bench.ledger.orphans(), None);
}

#[test]
fn a_delete_that_outlives_the_limit_is_left_for_the_job() {
	struct Silent;

	impl TokenRegistry for Silent {
		async fn register(
			&self,
			_token: &str,
			_profile_id: &str,
		) -> RelayAnswer {
			RelayAnswer::Accepted
		}

		async fn unregister(
			&self,
			_token: &str,
			_profile_id: &str,
		) -> RelayAnswer {
			RelayAnswer::Accepted
		}

		async fn unregister_within(
			&self,
			_token: &str,
			_profile_id: &str,
			_limit_ms: i64,
		) -> Option<RelayAnswer> {
			None
		}
	}

	let bench = PairingBench::new();
	stopped(&bench, "id:t1", Stop::Unverified);
	let registrar =
		Registrar::in_lane(&bench.ledger, &Silent, &Settled, &bench.lane);
	assert_eq!(
		ready_now(registrar.delete_orphans_promptly(&|| 0)),
		RelayOutcome::Failed
	);
	assert_eq!(orphan_tokens(&bench), Some(set(&["id:t1"])));
	assert_eq!(ready_now(registrar.delete_orphans()), RelayOutcome::Done);
	assert_eq!(bench.ledger.orphans(), None);
}

#[test]
fn the_dropped_token_count_is_reported_outside_the_ledger_lock() {
	use std::sync::{Arc, OnceLock, Weak};

	type Shared = Ledger<SharedStore>;
	let ledger_cell: Arc<OnceLock<Weak<Shared>>> = Arc::new(OnceLock::new());
	let seen = Arc::new(Mutex::new(Vec::new()));
	let (cell, report) = (Arc::clone(&ledger_cell), Arc::clone(&seen));
	let ledger = Arc::new(
		Ledger::new(SharedStore(Mutex::new(MemoryStore::default())), || NOW)
			.on_tokens_dropped(move |count| {
				let ledger = cell.get().and_then(Weak::upgrade).unwrap();
				report.lock().unwrap().push((count, ledger.locked()));
			}),
	);
	ledger_cell.set(Arc::downgrade(&ledger)).ok();
	for (token, profile_id) in [("id:t0", OTHER_PROFILE), ("id:t1", PROFILE)] {
		ledger
			.commit(&crate::ledger::RelayCommitment {
				instance: "relay-a".to_owned(),
				relay_key_hex: crate::test_support::REFERENCE_PUBLIC.to_owned(),
				profile_id: profile_id.to_owned(),
				fcm_token: Some(token.to_owned()),
				to: None,
				p256dh: crate::test_support::P256DH.to_owned(),
				credential: crate::credential::Credential::Auth(
					crate::test_support::AUTH_SECRET.to_owned(),
				),
				resync_ts: NOW,
			})
			.unwrap();
		ledger.forget(None).unwrap();
	}
	ledger.drop_orphans(None).unwrap();
	assert_eq!(*seen.lock().unwrap(), [(1, false), (1, false)]);
}

#[derive(Default)]
struct GatedGrindr {
	live: Mutex<BTreeSet<String>>,
	calls: Mutex<Vec<String>>,
	gate_registers: std::sync::atomic::AtomicBool,
	gate_unregisters: std::sync::atomic::AtomicBool,
	registers_open: tokio::sync::Notify,
	unregisters_open: tokio::sync::Notify,
}

impl GatedGrindr {
	fn called(&self, call: &str) -> bool {
		self.calls.lock().unwrap().iter().any(|made| made == call)
	}

	fn open_registers(&self) {
		self.gate_registers
			.store(false, std::sync::atomic::Ordering::SeqCst);
		self.registers_open.notify_one();
	}

	fn open_unregisters(&self) {
		self.gate_unregisters
			.store(false, std::sync::atomic::Ordering::SeqCst);
		self.unregisters_open.notify_one();
	}
}

impl TokenRegistry for GatedGrindr {
	fn register(
		&self,
		token: &str,
		_profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send {
		let token = token.to_owned();
		async move {
			self.calls.lock().unwrap().push(format!("register {token}"));
			if self
				.gate_registers
				.load(std::sync::atomic::Ordering::SeqCst)
			{
				self.registers_open.notified().await;
			}
			self.live.lock().unwrap().insert(token);
			RelayAnswer::Accepted
		}
	}

	fn unregister(
		&self,
		token: &str,
		_profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send {
		let token = token.to_owned();
		async move {
			self.calls
				.lock()
				.unwrap()
				.push(format!("unregister {token}"));
			if self
				.gate_unregisters
				.load(std::sync::atomic::Ordering::SeqCst)
			{
				self.unregisters_open.notified().await;
			}
			self.live.lock().unwrap().remove(&token);
			RelayAnswer::Accepted
		}
	}

	fn unregister_within(
		&self,
		token: &str,
		profile_id: &str,
		_limit_ms: i64,
	) -> impl Future<Output = Option<RelayAnswer>> + Send {
		let unregistering = self.unregister(token, profile_id);
		async move { Some(unregistering.await) }
	}
}

struct Concurrent {
	ledger: Ledger<SharedStore>,
	grindr: GatedGrindr,
	lane: GrindrLane,
}

impl Concurrent {
	fn new() -> std::sync::Arc<Concurrent> {
		std::sync::Arc::new(Concurrent {
			ledger: Ledger::new(
				SharedStore(Mutex::new(MemoryStore::default())),
				|| NOW,
			),
			grindr: GatedGrindr::default(),
			lane: GrindrLane::new(),
		})
	}

	fn pair(&self, token: &str) {
		self.ledger
			.commit(&crate::ledger::RelayCommitment {
				instance: "relay-a".to_owned(),
				relay_key_hex: crate::test_support::REFERENCE_PUBLIC.to_owned(),
				profile_id: PROFILE.to_owned(),
				fcm_token: Some(token.to_owned()),
				to: None,
				p256dh: crate::test_support::P256DH.to_owned(),
				credential: crate::credential::Credential::Auth(
					crate::test_support::AUTH_SECRET.to_owned(),
				),
				resync_ts: NOW,
			})
			.unwrap();
	}

	fn registrar(&self) -> Registrar<'_, SharedStore, GatedGrindr, Settled> {
		Registrar::in_lane(&self.ledger, &self.grindr, &Settled, &self.lane)
	}

	async fn until_called(&self, call: &str) {
		tokio::time::timeout(PATIENCE, async {
			while !self.grindr.called(call) {
				tokio::task::yield_now().await;
			}
		})
		.await
		.expect("the call was never made");
	}
}

const ORPHAN: &str = "id:orphan";
const SETTLE_MS: u64 = 100;
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(10);

async fn within<F: Future>(future: F) -> F::Output {
	tokio::time::timeout(PATIENCE, future)
		.await
		.expect("the call never finished")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_registration_that_waited_for_the_lane_reads_the_pairing_again_once_it_holds_it(
) {
	let world = Concurrent::new();
	world.pair(ORPHAN);
	world.ledger.forget(None).unwrap();
	world.pair(PAIRED);
	world
		.grindr
		.gate_unregisters
		.store(true, std::sync::atomic::Ordering::SeqCst);
	let deleting = tokio::spawn({
		let world = std::sync::Arc::clone(&world);
		async move { world.registrar().delete_orphans().await }
	});
	world.until_called(&format!("unregister {ORPHAN}")).await;
	let registering = tokio::spawn({
		let world = std::sync::Arc::clone(&world);
		async move { world.registrar().register().await }
	});
	tokio::time::sleep(std::time::Duration::from_millis(SETTLE_MS)).await;

	world.ledger.forget(Some(Stop::Unverified)).unwrap();
	world.grindr.open_unregisters();
	assert_eq!(within(deleting).await.unwrap(), RelayOutcome::Done);
	assert_eq!(within(registering).await.unwrap(), RelayOutcome::Unpaired);
	assert!(!world.grindr.called(&format!("register {PAIRED}")));
	assert!(world.grindr.live.lock().unwrap().is_empty());
	assert_eq!(world.ledger.orphans(), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_never_overlaps_a_registration_in_flight() {
	let world = Concurrent::new();
	world.pair(PAIRED);
	world
		.grindr
		.gate_registers
		.store(true, std::sync::atomic::Ordering::SeqCst);
	let registering = tokio::spawn({
		let world = std::sync::Arc::clone(&world);
		async move { world.registrar().register().await }
	});
	world.until_called(&format!("register {PAIRED}")).await;

	world.ledger.forget(Some(Stop::Unverified)).unwrap();
	let deleting = tokio::spawn({
		let world = std::sync::Arc::clone(&world);
		async move { world.registrar().delete_orphans_promptly(&|| 0).await }
	});
	tokio::time::sleep(std::time::Duration::from_millis(SETTLE_MS)).await;
	assert!(!world.grindr.called(&format!("unregister {PAIRED}")));

	world.grindr.open_registers();
	assert_eq!(within(registering).await.unwrap(), RelayOutcome::Done);
	assert_eq!(within(deleting).await.unwrap(), RelayOutcome::Done);
	assert!(world.grindr.live.lock().unwrap().is_empty());
	assert_eq!(world.ledger.orphans(), None);
}

#[test]
fn a_registration_in_flight_when_the_server_pauses_cannot_land_after_the_pause_deletes(
) {
	let held = Held::new();
	held.hold_registers();
	held.pair(PAIRED, PROFILE);
	let registrar = held.registrar();
	let mut in_flight = pin!(registrar.register());
	assert!(poll_once(in_flight.as_mut()).is_pending());

	held.ledger.pause().unwrap();
	let pausing_registrar = held.registrar();
	let mut pausing = pin!(pausing_registrar.register());
	assert!(poll_once(pausing.as_mut()).is_pending());
	assert_eq!(held.grindr.calls(), [format!("register {PAIRED}")]);

	held.grindr.release(RelayAnswer::Accepted);
	assert!(poll_once(in_flight.as_mut()).is_ready());
	assert_eq!(
		poll_once(pausing.as_mut()),
		std::task::Poll::Ready(RelayOutcome::Done)
	);
	assert_eq!(
		held.grindr.calls(),
		[format!("register {PAIRED}"), format!("unregister {PAIRED}")]
	);
	assert!(held.grindr.live().is_empty());
	assert!(held.ledger.registered().is_empty());
	assert_eq!(held.ledger.fcm_token().as_deref(), Some(PAIRED));
	assert!(held.ledger.paused());
	assert!(!held.ledger.registration_due());
}

#[test]
fn a_pause_resumed_after_its_delete_registers_the_same_token_again() {
	let held = Held::new();
	held.pair(PAIRED, PROFILE);
	held.ledger.record_registered(PAIRED).unwrap();
	held.ledger.pause().unwrap();
	assert!(held.ledger.registration_due());
	assert_eq!(ready_now(held.registrar().register()), RelayOutcome::Done);
	assert_eq!(held.grindr.calls(), [format!("unregister {PAIRED}")]);
	assert!(!held.ledger.registration_due());

	held.ledger.resume().unwrap();
	assert!(held.ledger.registration_due());
	assert_eq!(ready_now(held.registrar().register()), RelayOutcome::Done);
	assert_eq!(
		held.grindr.calls(),
		[format!("unregister {PAIRED}"), format!("register {PAIRED}")]
	);
	assert_eq!(held.grindr.live(), set(&[PAIRED]));
	assert_eq!(held.ledger.registered(), set(&[PAIRED]));
	assert!(!held.ledger.registration_due());
}

#[test]
fn a_pause_resumed_while_its_delete_waits_in_the_lane_leaves_the_token_registered(
) {
	let held = Held::new();
	held.hold_registers();
	held.pair(PAIRED, PROFILE);
	let registrar = held.registrar();
	let mut holding_the_lane = pin!(registrar.register());
	assert!(poll_once(holding_the_lane.as_mut()).is_pending());

	held.ledger.pause().unwrap();
	let queued_registrar = held.registrar();
	let mut queued = pin!(queued_registrar.register());
	assert!(poll_once(queued.as_mut()).is_pending());
	held.ledger.resume().unwrap();

	*held.grindr.hold_registers.lock().unwrap() = false;
	held.grindr.release(RelayAnswer::Accepted);
	assert!(poll_once(holding_the_lane.as_mut()).is_ready());
	assert_eq!(
		poll_once(queued.as_mut()),
		std::task::Poll::Ready(RelayOutcome::Done)
	);
	assert!(!held
		.grindr
		.calls()
		.iter()
		.any(|call| call.starts_with("unregister")));
	assert_eq!(held.grindr.live(), set(&[PAIRED]));
	assert_eq!(held.ledger.registered(), set(&[PAIRED]));
	assert!(!held.ledger.paused());
}
