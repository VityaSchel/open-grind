use std::collections::BTreeSet;
use std::future::Future;
use std::sync::Mutex;

use super::{Registrar, RelayAnswer, RelayOutcome, TokenRegistry};
use crate::ledger::{Edit, Ledger, RelayBreak, Store};
use crate::test_support::{
	ready_now, set, FakeGrindr, MemoryStore, Pairing, PairingBench, NOW,
	OTHER_PROFILE, PROFILE,
};

fn registrar(bench: &PairingBench) -> Registrar<'_, MemoryStore, FakeGrindr> {
	Registrar::new(&bench.ledger, &bench.grindr)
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
	ledger.record_registered("id:t0");
	bench.pair_token("relay-b", "id:t1");
	ledger.record_registered("id:t1");
	bench.grindr.answer_unregisters(|_| RelayAnswer::Retryable);
	assert_eq!(unregister_all(&bench), RelayOutcome::Failed);
	assert!(ledger.forget());
	assert!(!ledger.paired());
	assert_eq!(ledger.every_token(), set(&[]));
	let orphans = ledger.orphans().unwrap();
	assert_eq!(orphans.profile_id, PROFILE);
	assert_eq!(orphans.tokens, set(&["id:t0", "id:t1"]));
}

#[test]
fn forgetting_the_pairing_after_every_delete_succeeded_leaves_no_orphans() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	bench.pair_token("relay-a", "id:t0");
	ledger.record_registered("id:t0");
	assert_eq!(unregister_all(&bench), RelayOutcome::Done);
	assert!(!ledger.forget());
	assert_eq!(ledger.orphans(), None);
	assert!(bench.values().is_empty());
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
	assert!(!bench.ledger.forget());
}

#[test]
fn a_registration_attempt_makes_a_deleted_token_count_as_undeleted_again() {
	let bench = PairingBench::new();
	bench.pair_token("relay-a", "id:t0");
	unregister_all(&bench);
	bench.grindr.answer_registers(|_| RelayAnswer::Retryable);
	assert_eq!(register(&bench), RelayOutcome::Failed);
	assert!(bench.ledger.forget());
	assert_eq!(orphan_tokens(&bench), Some(set(&["id:t0"])));
}

#[test]
fn a_resync_with_a_new_token_is_undeleted_even_after_the_old_token_was_deleted()
{
	let bench = PairingBench::new();
	bench.pair_token("relay-a", "id:t0");
	unregister_all(&bench);
	bench.ledger.accept_resync("relay-a", NOW + 10, "id:t1");
	assert_eq!(bench.ledger.every_token(), set(&["id:t1"]));
}

#[test]
fn forgetting_without_any_relay_state_writes_nothing() {
	let bench = PairingBench::new();
	assert!(!bench.ledger.forget());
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
	bench.ledger.forget();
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
	assert!(bench.values().is_empty());
}

#[test]
fn orphans_are_deleted_under_the_profile_that_registered_them() {
	let bench = PairingBench::new();
	bench.pair(Pairing {
		token: "id:t0",
		profile_id: OTHER_PROFILE,
		..Pairing::default()
	});
	bench.ledger.forget();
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
	bench.ledger.forget();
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
	bench.ledger.forget();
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
	bench.ledger.forget();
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
	bench.ledger.forget();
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
	bench.ledger.record_registered("id:t0");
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
	bench.ledger.record_registered("id:t0");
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
	bench.ledger.record_registered("id:t0");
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

	fn edit(&self, edits: Vec<Edit>) {
		self.0.lock().unwrap().edit(edits);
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
}

fn spawnable<F: Future + Send>(future: F) -> F {
	future
}

#[test]
fn registrar_futures_can_move_across_threads_over_a_thread_safe_store() {
	let ledger =
		Ledger::new(SharedStore(Mutex::new(MemoryStore::default())), || NOW);
	let registry = AcceptingRegistry;
	let registrar = Registrar::new(&ledger, &registry);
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
		.mark_broken(RelayBreak::EndpointChanged, "relay-a", None);
	assert_eq!(register(&bench), RelayOutcome::Unpaired);
	assert!(bench.grindr.calls().is_empty());
}
