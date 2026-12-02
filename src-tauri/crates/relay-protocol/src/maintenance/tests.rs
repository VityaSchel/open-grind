use std::cell::RefCell;

use super::{
	CheckStart, CheckTrigger, LookupAnswer, Maintenance, UnenrollAnswer,
	Upkeep, CHECK_INTERVAL_SECONDS, CHECK_SPACING_SECONDS,
};
use crate::ledger::{RelayBreak, RelayRecord};
use crate::registrar::RelayOutcome;
use crate::stop::{KillSwitch, Shutdown, Stop, StopRetry};
use crate::test_support::{
	other_record, ready_now, record, set, PairingBench, DAY, NOW, PROFILE,
};

struct Idle;

impl Shutdown for Idle {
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
		Ok(())
	}

	fn schedule_stop_retry(&self, _retry: StopRetry<()>) {}
}

type LookupReply = Box<dyn Fn() -> LookupAnswer>;

struct Server {
	calls: RefCell<Vec<String>>,
	lookup: RefCell<LookupReply>,
}

impl Server {
	fn new() -> Server {
		Server {
			calls: RefCell::new(Vec::new()),
			lookup: RefCell::new(Box::new(|| {
				LookupAnswer::Ready(Some("id:t1".to_owned()))
			})),
		}
	}

	fn answer(&self, answer: impl Fn() -> LookupAnswer + 'static) {
		*self.lookup.borrow_mut() = Box::new(answer);
	}

	fn calls(&self) -> usize {
		self.calls.borrow().len()
	}

	fn clear(&self) {
		self.calls.borrow_mut().clear();
	}
}

fn retry(after_seconds: Option<i64>) -> LookupAnswer {
	LookupAnswer::Retry { after_seconds }
}

fn check(
	bench: &PairingBench,
	server: &Server,
	trigger: CheckTrigger,
) -> Upkeep {
	let kill_switch = KillSwitch::isolated(&bench.ledger, &Idle);
	let maintenance = Maintenance::new(&kill_switch);
	match maintenance.start_check(trigger) {
		CheckStart::Skip(upkeep) => upkeep,
		CheckStart::Lookup(target) => {
			server.calls.borrow_mut().push("lookup".to_owned());
			let answer = (server.lookup.borrow())();
			let upkeep = maintenance.looked_up(&target, answer);
			if let Upkeep::Adopt(token) = &upkeep {
				ready_now(bench.registrar().adopt(&target, token));
			}
			upkeep
		}
	}
}

fn opens(bench: &PairingBench, server: &Server) -> Upkeep {
	check(bench, server, CheckTrigger::AppOpened)
}

fn hourly(bench: &PairingBench, server: &Server) -> Upkeep {
	check(bench, server, CheckTrigger::Scheduled)
}

fn unenroll_orphans(
	bench: &PairingBench,
	send: impl Fn(&RelayRecord) -> UnenrollAnswer,
) -> (RelayOutcome, Vec<RelayRecord>) {
	let kill_switch = KillSwitch::isolated(&bench.ledger, &Idle);
	let mut unenrolls = Maintenance::new(&kill_switch).unenrolls();
	let mut sent = Vec::new();
	while let Some(record) = unenrolls.next_record() {
		sent.push(record.clone());
		let answer = send(&record);
		unenrolls.answered(&record, answer);
	}
	(unenrolls.outcome(), sent)
}

#[test]
fn a_check_passes_the_record_lookup_and_adopts_a_token_the_server_rotated() {
	let bench = PairingBench::new();
	let server = Server::new();
	bench.pair_token("relay-a", "id:t0");
	bench.ledger.record_registered("id:t0").unwrap();
	assert_eq!(hourly(&bench, &server), Upkeep::Adopt("id:t1".to_owned()));
	assert_eq!(server.calls(), 1);
	assert_eq!(bench.ledger.fcm_token().as_deref(), Some("id:t1"));
	assert_eq!(bench.ledger.registered(), set(&["id:t1"]));
	assert_eq!(bench.ledger.pending_delete(), set(&[]));
	assert_eq!(bench.ledger.broken(), None);
}

#[test]
fn a_check_from_opening_the_app_runs_at_most_every_fifteen_minutes() {
	let bench = PairingBench::new();
	let server = Server::new();
	bench.pair_instance("relay-a");
	assert_eq!(opens(&bench, &server), Upkeep::Done);
	server.clear();
	bench.advance(CHECK_INTERVAL_SECONDS - 1);
	assert_eq!(opens(&bench, &server), Upkeep::Done);
	assert_eq!(server.calls(), 0);
	bench.advance(1);
	opens(&bench, &server);
	assert_eq!(server.calls(), 1);
}

#[test]
fn an_unreachable_server_is_checked_again_on_the_next_chance_a_minute_later() {
	let bench = PairingBench::new();
	let server = Server::new();
	bench.pair_instance("relay-a");
	server.answer(|| retry(Some(10)));
	assert_eq!(opens(&bench, &server), Upkeep::Retry);
	server.answer(|| LookupAnswer::Registering);
	bench.advance(CHECK_SPACING_SECONDS);
	assert_eq!(opens(&bench, &server), Upkeep::Done);
}

#[test]
fn only_a_verification_failure_asks_for_the_kill_switch() {
	let bench = PairingBench::new();
	let server = Server::new();
	bench.pair_instance("relay-a");
	for failing in [retry(None), LookupAnswer::Refused] {
		server.answer(move || failing.clone());
		assert_eq!(hourly(&bench, &server), Upkeep::Retry);
		bench.advance(CHECK_SPACING_SECONDS);
	}
	server.answer(|| LookupAnswer::Unverified);
	assert_eq!(hourly(&bench, &server), Upkeep::Stop(Stop::Unverified));
}

#[test]
fn a_failed_verification_asks_for_the_kill_switch_even_when_the_check_cannot_be_recorded(
) {
	for (answer, stop) in [
		(LookupAnswer::Unverified, Stop::Unverified),
		(LookupAnswer::Outdated, Stop::Outdated),
	] {
		let bench = PairingBench::new();
		let server = Server::new();
		bench.pair_instance("relay-a");
		bench.ledger.store().refuse("last_check");
		server.answer(move || answer.clone());
		assert_eq!(hourly(&bench, &server), Upkeep::Stop(stop), "{stop:?}");
	}
}

#[test]
fn a_server_image_this_build_does_not_approve_asks_for_the_kill_switch_as_outdated(
) {
	let bench = PairingBench::new();
	let server = Server::new();
	bench.pair_instance("relay-a");
	server.answer(|| LookupAnswer::Outdated);
	assert_eq!(hourly(&bench, &server), Upkeep::Stop(Stop::Outdated));
	assert!(Stop::Outdated.prompts_update());
	assert_eq!(bench.ledger.broken(), None);
}

#[test]
fn a_server_without_stable_pauses_the_pairing_and_keeps_everything_else() {
	let bench = PairingBench::new();
	let server = Server::new();
	bench.pair_instance("relay-a");
	let enrollment = bench.ledger.enrollment();
	server.answer(|| LookupAnswer::Paused);
	assert_eq!(hourly(&bench, &server), Upkeep::Paused);
	assert!(bench.ledger.paused());
	assert_eq!(bench.ledger.instance().as_deref(), Some("relay-a"));
	assert_eq!(bench.ledger.enrollment(), enrollment);
	assert_eq!(bench.ledger.broken(), None);
	assert_eq!(bench.ledger.unfinished_stop(), None);
	assert!(bench.ledger.orphaned_records().is_empty());
	assert_eq!(hourly(&bench, &server), Upkeep::Done);
	assert_eq!(server.calls(), 1);
}

#[test]
fn the_first_check_a_server_passes_ends_the_pause() {
	for passed in [
		LookupAnswer::Ready(None),
		LookupAnswer::Ready(Some("id:t1".to_owned())),
		LookupAnswer::Registering,
		LookupAnswer::Rejected,
		LookupAnswer::Gone,
		LookupAnswer::CredentialRejected,
		LookupAnswer::Refused,
	] {
		let bench = PairingBench::new();
		let server = Server::new();
		bench.pair_instance("relay-a");
		bench.ledger.pause().unwrap();
		let answer = passed.clone();
		server.answer(move || answer.clone());
		hourly(&bench, &server);
		assert!(!bench.ledger.paused(), "{passed:?}");
	}
}

#[test]
fn a_check_that_proves_nothing_keeps_the_pause() {
	for kept in [
		retry(None),
		retry(Some(30)),
		LookupAnswer::Paused,
		LookupAnswer::Unverified,
		LookupAnswer::Outdated,
	] {
		let bench = PairingBench::new();
		let server = Server::new();
		bench.pair_instance("relay-a");
		bench.ledger.pause().unwrap();
		let answer = kept.clone();
		server.answer(move || answer.clone());
		hourly(&bench, &server);
		assert!(bench.ledger.paused(), "{kept:?}");
	}
}

#[test]
fn a_failed_check_after_a_pause_stops_as_usual_ends_the_pause_and_is_told_once()
{
	for (answer, stop) in [
		(LookupAnswer::Unverified, Stop::Unverified),
		(LookupAnswer::Outdated, Stop::Outdated),
	] {
		let bench = PairingBench::new();
		let server = Server::new();
		bench.pair_instance("relay-a");
		server.answer(|| LookupAnswer::Paused);
		assert_eq!(hourly(&bench, &server), Upkeep::Paused, "{stop:?}");
		bench.advance(DAY);
		server.answer(move || answer.clone());
		assert_eq!(hourly(&bench, &server), Upkeep::Stop(stop), "{stop:?}");
		let kill_switch = KillSwitch::isolated(&bench.ledger, &Idle);
		assert!(kill_switch.fire_on(stop), "{stop:?}");
		assert!(!bench.ledger.paused(), "{stop:?}");
		assert_eq!(bench.ledger.instance(), None, "{stop:?}");
		assert_eq!(bench.ledger.take_stop().unwrap(), Some(stop));
		assert_eq!(bench.ledger.take_stop().unwrap(), None, "{stop:?}");
	}
}

#[test]
fn a_record_the_server_rejected_breaks_the_pairing() {
	for (answer, expected) in [
		(LookupAnswer::Rejected, RelayBreak::RecordGone),
		(
			LookupAnswer::CredentialRejected,
			RelayBreak::CredentialRejected,
		),
	] {
		let bench = PairingBench::new();
		let server = Server::new();
		bench.pair_instance("relay-a");
		server.answer(move || answer.clone());
		assert_eq!(hourly(&bench, &server), Upkeep::Done);
		assert_eq!(bench.ledger.broken(), Some(expected));
	}
}

#[test]
fn a_record_the_server_lost_breaks_nothing_and_asks_for_a_new_enrollment() {
	let bench = PairingBench::new();
	let server = Server::new();
	bench.pair_instance("relay-a");
	server.answer(|| LookupAnswer::Gone);
	assert_eq!(hourly(&bench, &server), Upkeep::Gone);
	assert_eq!(bench.ledger.broken(), None);
}

#[test]
fn a_record_lost_by_a_pairing_that_was_replaced_meanwhile_asks_for_nothing() {
	let bench = PairingBench::new();
	bench.pair_instance("relay-a");
	let kill_switch = KillSwitch::isolated(&bench.ledger, &Idle);
	let maintenance = Maintenance::new(&kill_switch);
	let CheckStart::Lookup(target) =
		maintenance.start_check(CheckTrigger::Scheduled)
	else {
		panic!("a check was due");
	};
	bench
		.ledger
		.commit(&crate::ledger::RelayCommitment {
			p256dh: crate::test_support::OTHER_P256DH.to_owned(),
			..commitment_of(&bench)
		})
		.unwrap();
	assert_eq!(
		maintenance.looked_up(&target, LookupAnswer::Gone),
		Upkeep::Done
	);
}

fn commitment_of(bench: &PairingBench) -> crate::ledger::RelayCommitment {
	let enrollment = bench.ledger.enrollment().expect("enrolled");
	crate::ledger::RelayCommitment {
		instance: "relay-b".to_owned(),
		relay_key_hex: bench.ledger.relay_key().expect("pinned").hex(),
		profile_id: PROFILE.to_owned(),
		fcm_token: Some("id:t2".to_owned()),
		to: enrollment.to,
		p256dh: enrollment.p256dh,
		credential: enrollment.credential,
		resync_ts: NOW,
	}
}

#[test]
fn a_lookup_answer_for_a_pairing_that_changed_meanwhile_adopts_nothing() {
	let bench = PairingBench::new();
	bench.pair_token("relay-a", "id:t0");
	let kill_switch = KillSwitch::isolated(&bench.ledger, &Idle);
	let maintenance = Maintenance::new(&kill_switch);
	let CheckStart::Lookup(target) =
		maintenance.start_check(CheckTrigger::Scheduled)
	else {
		panic!("a check was due");
	};
	bench.ledger.commit(&commitment_of(&bench)).unwrap();
	assert_eq!(
		maintenance
			.looked_up(&target, LookupAnswer::Ready(Some("id:t9".to_owned()))),
		Upkeep::Done
	);
	assert_eq!(bench.ledger.fcm_token().as_deref(), Some("id:t2"));
}

#[test]
fn the_fifteen_minutes_are_not_used_up_by_a_check_that_did_not_get_through() {
	assert_eq!(CHECK_INTERVAL_SECONDS, 15 * 60);
	let bench = PairingBench::new();
	let server = Server::new();
	bench.pair_instance("relay-a");
	for failing in [retry(None), LookupAnswer::Refused] {
		server.answer(|| LookupAnswer::Registering);
		bench.advance(CHECK_INTERVAL_SECONDS);
		server.answer(move || failing.clone());
		assert_eq!(opens(&bench, &server), Upkeep::Retry);
		server.answer(|| LookupAnswer::Registering);
		bench.advance(CHECK_SPACING_SECONDS);
		server.clear();
		assert_eq!(opens(&bench, &server), Upkeep::Done);
		assert_eq!(server.calls(), 1);
	}
}

#[test]
fn opening_the_app_over_and_over_asks_a_healthy_server_once_per_fifteen_minutes(
) {
	let bench = PairingBench::new();
	let server = Server::new();
	server.answer(|| LookupAnswer::Registering);
	bench.pair_instance("relay-a");
	for _ in 0..60 * 60 {
		opens(&bench, &server);
		bench.advance(1);
	}
	assert_eq!(server.calls(), 4);
}

#[test]
fn opening_the_app_over_and_over_asks_a_failing_server_at_most_once_a_minute_and_no_sooner_than_it_asked(
) {
	for (answer, most) in [
		(retry(None), 60),
		(retry(Some(5)), 60),
		(retry(Some(300)), 12),
	] {
		let bench = PairingBench::new();
		let server = Server::new();
		bench.pair_instance("relay-a");
		bench.advance(CHECK_INTERVAL_SECONDS);
		server.answer(move || answer.clone());
		for _ in 0..60 * 60 {
			opens(&bench, &server);
			bench.advance(1);
		}
		assert_eq!(server.calls(), most);
	}
}

#[test]
fn the_hourly_check_runs_although_the_app_checked_a_few_minutes_ago() {
	let bench = PairingBench::new();
	let server = Server::new();
	server.answer(|| LookupAnswer::Registering);
	bench.pair_instance("relay-a");
	opens(&bench, &server);
	server.clear();
	bench.advance(5 * 60);
	assert_eq!(hourly(&bench, &server), Upkeep::Done);
	assert_eq!(server.calls(), 1);
}

#[test]
fn opening_the_app_and_the_hourly_check_at_once_run_once_whichever_comes_first()
{
	type Run = fn(&PairingBench, &Server) -> Upkeep;
	for order in [[opens as Run, hourly as Run], [hourly as Run, opens as Run]]
	{
		let bench = PairingBench::new();
		let server = Server::new();
		server.answer(|| LookupAnswer::Registering);
		bench.pair_instance("relay-a");
		bench.advance(CHECK_INTERVAL_SECONDS);
		for run in order {
			run(&bench, &server);
		}
		assert_eq!(server.calls(), 1);
	}
}

#[test]
fn an_hourly_check_right_after_one_that_failed_asks_nothing_and_is_tried_again()
{
	let bench = PairingBench::new();
	let server = Server::new();
	bench.pair_instance("relay-a");
	server.answer(|| retry(None));
	opens(&bench, &server);
	server.clear();
	assert_eq!(hourly(&bench, &server), Upkeep::Retry);
	assert_eq!(server.calls(), 0);
	bench.advance(CHECK_SPACING_SECONDS);
	server.answer(|| LookupAnswer::Registering);
	assert_eq!(hourly(&bench, &server), Upkeep::Done);
	assert_eq!(server.calls(), 1);
}

#[test]
fn a_clock_set_back_stops_no_check() {
	let bench = PairingBench::new();
	let server = Server::new();
	server.answer(|| LookupAnswer::Registering);
	bench.pair_instance("relay-a");
	opens(&bench, &server);
	bench.advance(-DAY);
	server.clear();
	assert_eq!(opens(&bench, &server), Upkeep::Done);
	assert_eq!(server.calls(), 1);
	server.answer(|| retry(None));
	bench.advance(DAY);
	opens(&bench, &server);
	bench.advance(-2 * DAY);
	server.answer(|| LookupAnswer::Registering);
	server.clear();
	assert_eq!(opens(&bench, &server), Upkeep::Done);
	assert_eq!(server.calls(), 1);
}

#[test]
fn a_check_is_put_off_for_ten_minutes_at_most_however_long_the_server_asks() {
	let bench = PairingBench::new();
	bench.pair_instance("relay-a");
	bench.ledger.put_off_check(DAY).unwrap();
	assert!(bench.ledger.check_put_off());
	bench.advance(10 * 60 - 1);
	assert!(bench.ledger.check_put_off());
	bench.advance(1);
	assert!(!bench.ledger.check_put_off());
}

#[test]
fn a_check_is_recorded_only_for_a_pairing() {
	let bench = PairingBench::new();
	assert!(bench.ledger.check_due(1));
	bench.ledger.record_checked().unwrap();
	assert!(bench.ledger.check_due(1));
	bench.pair_instance("relay-a");
	bench.ledger.record_checked().unwrap();
	assert!(!bench.ledger.check_due(1));
	bench.advance(1);
	assert!(bench.ledger.check_due(1));
	bench.ledger.record_checked().unwrap();
	bench.ledger.put_off_check(60).unwrap();
	bench.pair_instance("relay-b");
	assert!(bench.ledger.check_due(1));
	assert!(!bench.ledger.check_put_off());
}

#[test]
fn a_token_the_old_server_rotated_before_it_exits_is_registered() {
	let bench = PairingBench::new();
	let server = Server::new();
	bench.pair_token("relay-a", "id:t0");
	bench.ledger.record_registered("id:t0").unwrap();
	server.answer(|| LookupAnswer::Ready(Some("id:rotated".to_owned())));
	assert_eq!(
		hourly(&bench, &server),
		Upkeep::Adopt("id:rotated".to_owned())
	);
	assert_eq!(
		bench.grindr.calls(),
		[
			format!("register id:rotated {PROFILE}"),
			format!("unregister id:t0 {PROFILE}")
		]
	);
	assert_eq!(bench.ledger.every_token(), set(&["id:rotated"]));
}

#[test]
fn an_enrollment_a_killed_process_confirmed_is_found_by_its_new_token() {
	let bench = PairingBench::new();
	let server = Server::new();
	bench.pair_token("relay-a", "id:old");
	bench.ledger.record_registered("id:old").unwrap();
	server.answer(|| LookupAnswer::Ready(Some("id:found".to_owned())));
	assert_eq!(
		hourly(&bench, &server),
		Upkeep::Adopt("id:found".to_owned())
	);
	assert_eq!(server.calls(), 1);
	assert_eq!(bench.ledger.fcm_token().as_deref(), Some("id:found"));
	assert_eq!(
		bench.grindr.calls(),
		[
			format!("register id:found {PROFILE}"),
			format!("unregister id:old {PROFILE}")
		]
	);
	assert_eq!(bench.ledger.every_token(), set(&["id:found"]));
	assert!(!bench.ledger.registration_due());
	server.answer(|| LookupAnswer::Ready(Some("id:found".to_owned())));
	bench.advance(CHECK_SPACING_SECONDS);
	assert_eq!(hourly(&bench, &server), Upkeep::Done);
}

#[test]
fn a_forgotten_pairing_is_unenrolled_with_the_stored_credential() {
	let bench = PairingBench::new();
	bench.pair_instance("relay-a");
	assert!(bench.ledger.forget(None).unwrap());
	let (outcome, sent) = unenroll_orphans(&bench, |_| UnenrollAnswer::Done);
	assert_eq!(outcome, RelayOutcome::Done);
	assert_eq!(sent, [record()]);
	assert_eq!(bench.ledger.orphaned_records(), Default::default());
}

#[test]
fn a_record_the_server_no_longer_knows_or_refuses_counts_as_unenrolled() {
	for answer in [
		UnenrollAnswer::Gone,
		UnenrollAnswer::CredentialRejected,
		UnenrollAnswer::Refused,
	] {
		let bench = PairingBench::new();
		bench.ledger.queue_unenroll(&record()).unwrap();
		let (outcome, _) = unenroll_orphans(&bench, |_| answer);
		assert_eq!(outcome, RelayOutcome::Done, "{answer:?}");
		assert_eq!(
			bench.ledger.orphaned_records(),
			Default::default(),
			"{answer:?}"
		);
	}
}

#[test]
fn an_unreachable_server_keeps_the_record_and_asks_for_a_retry() {
	let bench = PairingBench::new();
	bench.ledger.queue_unenroll(&record()).unwrap();
	bench.ledger.queue_unenroll(&other_record()).unwrap();
	let (outcome, _) = unenroll_orphans(&bench, |candidate| {
		if *candidate == record() {
			UnenrollAnswer::Retry
		} else {
			UnenrollAnswer::Done
		}
	});
	assert_eq!(outcome, RelayOutcome::Failed);
	assert_eq!(bench.ledger.orphaned_records(), [record()].into());
}

#[test]
fn a_server_failing_verification_keeps_the_record_without_hammering_it() {
	for answer in [UnenrollAnswer::Unverified, UnenrollAnswer::Outdated] {
		let bench = PairingBench::new();
		bench.ledger.queue_unenroll(&record()).unwrap();
		let (outcome, sent) = unenroll_orphans(&bench, |_| answer);
		assert_eq!(outcome, RelayOutcome::Done, "{answer:?}");
		assert_eq!(sent.len(), 1, "{answer:?}");
		assert_eq!(
			bench.ledger.orphaned_records(),
			[record()].into(),
			"{answer:?}"
		);
	}
}

#[test]
fn an_unenroll_queued_before_the_bar_is_never_sent_not_even_once_the_user_pairs_again(
) {
	let bench = PairingBench::new();
	bench.ledger.queue_unenroll(&record()).unwrap();
	bench.ledger.bar_unenrolls().unwrap();
	bench.pair_instance("relay-b");
	let (outcome, sent) = unenroll_orphans(&bench, |_| UnenrollAnswer::Done);
	assert_eq!(outcome, RelayOutcome::Done);
	assert!(sent.is_empty());
}

#[test]
fn a_bar_while_unenrolls_are_being_sent_stops_the_ones_left() {
	let bench = PairingBench::new();
	bench.ledger.queue_unenroll(&record()).unwrap();
	bench.ledger.queue_unenroll(&other_record()).unwrap();
	let (outcome, sent) = unenroll_orphans(&bench, |_| {
		bench.ledger.bar_unenrolls().unwrap();
		UnenrollAnswer::Done
	});
	assert_eq!(outcome, RelayOutcome::Done);
	assert_eq!(sent.len(), 1);
}

#[test]
fn a_late_rejection_for_a_pairing_replaced_meanwhile_breaks_nothing() {
	for answer in [LookupAnswer::Rejected, LookupAnswer::CredentialRejected] {
		let bench = PairingBench::new();
		bench.pair_instance("relay-a");
		let kill_switch = KillSwitch::isolated(&bench.ledger, &Idle);
		let maintenance = Maintenance::new(&kill_switch);
		let CheckStart::Lookup(target) =
			maintenance.start_check(CheckTrigger::Scheduled)
		else {
			panic!("a check was due");
		};
		bench
			.ledger
			.commit(&crate::ledger::RelayCommitment {
				instance: "relay-a".to_owned(),
				p256dh: crate::test_support::OTHER_P256DH.to_owned(),
				..commitment_of(&bench)
			})
			.unwrap();
		assert_eq!(
			maintenance.looked_up(&target, answer.clone()),
			Upkeep::Done,
			"{answer:?}"
		);
		assert_eq!(bench.ledger.broken(), None, "{answer:?}");
	}
}
