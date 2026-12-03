use relay_protocol::{Credential, Edit, Enrollment, Stop, Store};
use serde_json::{json, Value};

use super::{
	Effect, HelperLedger, HelperView, LookupAnswer, NotOpened, TokenChange,
	LOOKUP_INTERVAL_SECONDS, LOOKUP_RETRY_SECONDS,
};
use crate::answer::{
	Answer, AnswerMessage, Broken, BrokenCause, EnrollmentState, Paired,
};
use crate::error::{CounterError, Field, LinkError, PairingError};
use crate::json::canonical;
use crate::key::{AccountTag, PairingKey, SetupId};
use crate::link::{read_link, Route, SealedLink};
use crate::seal::Nonce;
use crate::server::HelperServer;
use crate::test_support::{
	answer_link, answer_members, custom_server, opened_request,
	raw_answer_link, relay_key, Step, TestRelay, APP_KEY, FCM_TOKEN, P256DH,
};

const PROFILE: &str = "1234";
const NOW: i64 = 1_795_000_000;

type Helper = (PairingKey, AccountTag);

fn both_kinds() -> [HelperServer; 2] {
	[
		HelperServer::Official,
		HelperServer::Custom(custom_server()),
	]
}

fn kinds_stopped_by(stop: Stop) -> Vec<HelperServer> {
	match stop {
		Stop::Outdated => vec![HelperServer::Official],
		Stop::Unverified | Stop::Damaged => both_kinds().to_vec(),
	}
}

fn helper_side(link: &SealedLink) -> Helper {
	let key = read_link(link.as_str()).unwrap().carried_key.unwrap();
	let account = opened_request(link, &key)["account"]
		.as_str()
		.and_then(AccountTag::parse)
		.unwrap();
	(key, account)
}

fn only_link(effects: &[Effect]) -> &SealedLink {
	match effects {
		[Effect::Open(link)] => link,
		_ => panic!("not one link: {effects:?}"),
	}
}

fn turned_on(
	relay: &TestRelay,
	server: HelperServer,
) -> (HelperLedger, Helper) {
	let mut ledger = HelperLedger::new();
	let effects = ledger.turn_on(server, None, &relay.kill_switch()).unwrap();
	let helper = helper_side(only_link(&effects));
	(ledger, helper)
}

fn answer(
	(key, account): &Helper,
	counter: i64,
	message: AnswerMessage,
) -> String {
	let answer = Answer {
		counter,
		account: account.clone(),
		message,
	};
	answer_link(key, &answer, Nonce::Random).into_string()
}

fn paired(fcm_token: Option<&str>) -> AnswerMessage {
	AnswerMessage::Paired(Paired {
		state: match fcm_token {
			Some(_) => EnrollmentState::Ready,
			None => EnrollmentState::Registering,
		},
		enrollment: enrollment(),
		relay_key: relay_key(),
		fcm_token: fcm_token.map(str::to_owned),
	})
}

fn enrollment() -> Enrollment {
	Enrollment {
		to: None,
		p256dh: P256DH.to_owned(),
		credential: Credential::AppKey(APP_KEY.to_owned()),
	}
}

fn broken() -> AnswerMessage {
	AnswerMessage::Broken(Broken {
		cause: BrokenCause::Verification,
		code: "kms-key:user".to_owned(),
		ts: NOW,
	})
}

fn paired_ledger(
	relay: &TestRelay,
	server: HelperServer,
) -> (HelperLedger, Helper) {
	let (mut ledger, helper) = turned_on(relay, server);
	ledger
		.receive(
			&answer(&helper, 1, paired(Some(FCM_TOKEN))),
			&relay.kill_switch(),
			PROFILE,
			NOW,
		)
		.unwrap();
	(ledger, helper)
}

fn later(
	ledger: &mut HelperLedger,
	relay: &TestRelay,
	answer: LookupAnswer,
) -> Vec<Effect> {
	let now = NOW + LOOKUP_INTERVAL_SECONDS;
	assert!(ledger.lookup_due(&relay.ledger, now).is_some());
	ledger
		.after_lookup(answer, &relay.kill_switch(), PROFILE, now)
		.unwrap()
}

#[test]
fn turning_on_sends_a_pair_link_and_shows_pairing() {
	let relay = TestRelay::new();
	let mut ledger = HelperLedger::new();
	assert_eq!(ledger.view(), HelperView::Off);
	let effects = ledger
		.turn_on(HelperServer::Official, None, &relay.kill_switch())
		.unwrap();
	assert_eq!(only_link(&effects).route(), Route::Pair);
	assert_eq!(ledger.view(), HelperView::Pairing);
	assert_eq!(ledger.lookup_due(&relay.ledger, NOW), None);
}

#[test]
fn a_paired_answer_with_a_token_commits_the_relay_ledger_and_registers_it() {
	for (server, instance) in [
		(HelperServer::Official, "official"),
		(
			HelperServer::Custom(custom_server()),
			"https://relay.example.org",
		),
	] {
		let relay = TestRelay::new();
		let (mut ledger, helper) = turned_on(&relay, server);
		let effects = ledger
			.receive(
				&answer(&helper, 1, paired(Some(FCM_TOKEN))),
				&relay.kill_switch(),
				PROFILE,
				NOW,
			)
			.unwrap();
		assert_eq!(effects, [Effect::GrindrToken(TokenChange::Register)]);
		assert_eq!(ledger.view(), HelperView::Paired, "{instance}");
		assert_eq!(relay.enrollment(), Some(enrollment()), "{instance}");
		assert_eq!(relay.fcm_token().as_deref(), Some(FCM_TOKEN));
		assert_eq!(relay.profile_id().as_deref(), Some(PROFILE));
		assert_eq!(relay.instance().as_deref(), Some(instance));
		assert_eq!(relay.relay_key(), Some(relay_key()), "{instance}");
	}
}

#[test]
fn a_paired_answer_without_a_token_waits_for_the_lookup_to_commit() {
	let relay = TestRelay::new();
	let (mut ledger, helper) = turned_on(&relay, HelperServer::Official);
	let effects = ledger
		.receive(
			&answer(&helper, 1, paired(None)),
			&relay.kill_switch(),
			PROFILE,
			NOW,
		)
		.unwrap();
	assert_eq!(effects, []);
	assert!(!relay.paired());
	assert_eq!(
		ledger.lookup_due(&relay.ledger, NOW + LOOKUP_INTERVAL_SECONDS),
		Some(enrollment())
	);
	assert_eq!(
		later(
			&mut ledger,
			&relay,
			LookupAnswer::Ready(FCM_TOKEN.to_owned())
		),
		[Effect::GrindrToken(TokenChange::Register)]
	);
	assert_eq!(relay.fcm_token().as_deref(), Some(FCM_TOKEN));
	assert_eq!(relay.enrollment(), Some(enrollment()));
}

#[test]
fn an_answer_that_fails_its_checks_changes_nothing() {
	let relay = TestRelay::new();
	let (mut ledger, helper) = turned_on(&relay, HelperServer::Official);
	let stranger = (helper.0.clone(), AccountTag::generate().unwrap());
	assert_eq!(
		ledger.receive(
			&answer(&stranger, 1, paired(Some(FCM_TOKEN))),
			&relay.kill_switch(),
			PROFILE,
			NOW
		),
		Err(PairingError::AccountMismatch)
	);
	let foreign = (PairingKey::generate().unwrap(), helper.1.clone());
	assert_eq!(
		ledger.receive(
			&answer(&foreign, 1, paired(Some(FCM_TOKEN))),
			&relay.kill_switch(),
			PROFILE,
			NOW
		),
		Err(PairingError::Link(LinkError::CannotOpen))
	);
	assert!(!relay.paired());
	assert_eq!(ledger.view(), HelperView::Pairing);
	let first = answer(&helper, 1, paired(Some(FCM_TOKEN)));
	ledger
		.receive(&first, &relay.kill_switch(), PROFILE, NOW)
		.unwrap();
	assert_eq!(
		ledger.receive(&first, &relay.kill_switch(), PROFILE, NOW),
		Err(PairingError::Counter(CounterError::Replayed))
	);
	assert_eq!(
		ledger.receive(
			&answer(&foreign, 2, broken()),
			&relay.kill_switch(),
			PROFILE,
			NOW
		),
		Err(PairingError::Link(LinkError::CannotOpen))
	);
	assert_eq!(
		ledger.receive(
			&answer(&helper, 1, broken()),
			&relay.kill_switch(),
			PROFILE,
			NOW
		),
		Err(PairingError::Counter(CounterError::Replayed))
	);
	assert!(relay.paired());
	assert_eq!(ledger.view(), HelperView::Paired);
}

#[test]
fn lookups_run_at_most_every_15_minutes_and_a_failed_one_soon_again() {
	let relay = TestRelay::new();
	let (mut ledger, _) = paired_ledger(&relay, HelperServer::Official);
	assert_eq!(ledger.lookup_due(&relay.ledger, NOW), None);
	assert_eq!(
		ledger.lookup_due(&relay.ledger, NOW + LOOKUP_INTERVAL_SECONDS - 1),
		None
	);
	let first = NOW + LOOKUP_INTERVAL_SECONDS;
	assert_eq!(ledger.lookup_due(&relay.ledger, first), Some(enrollment()));
	ledger
		.after_lookup(
			LookupAnswer::Transient {
				retry_after_seconds: None,
			},
			&relay.kill_switch(),
			PROFILE,
			first,
		)
		.unwrap();
	assert_eq!(
		ledger.lookup_due(&relay.ledger, first + LOOKUP_RETRY_SECONDS - 1),
		None
	);
	let second = first + LOOKUP_RETRY_SECONDS;
	assert!(ledger.lookup_due(&relay.ledger, second).is_some());
	ledger
		.after_lookup(
			LookupAnswer::Transient {
				retry_after_seconds: Some(600),
			},
			&relay.kill_switch(),
			PROFILE,
			second,
		)
		.unwrap();
	assert_eq!(ledger.lookup_due(&relay.ledger, second + 599), None);
	let third = second + 600;
	ledger
		.after_lookup(
			LookupAnswer::Registering,
			&relay.kill_switch(),
			PROFILE,
			third,
		)
		.unwrap();
	assert_eq!(
		ledger.lookup_due(&relay.ledger, third + LOOKUP_INTERVAL_SECONDS - 1),
		None
	);
	assert!(ledger
		.lookup_due(&relay.ledger, third + LOOKUP_INTERVAL_SECONDS)
		.is_some());
}

fn lookup_due_at(ledger: &HelperLedger, relay: &TestRelay, now: i64) -> bool {
	ledger.lookup_due(&relay.ledger, now).is_some()
}

#[test]
fn a_lookup_more_than_an_hour_ahead_is_due() {
	let relay = TestRelay::new();
	let (ledger, _) = paired_ledger(&relay, HelperServer::Official);
	for (ahead, due) in [
		(i64::MIN, true),
		(-1, true),
		(0, true),
		(1, false),
		(LOOKUP_INTERVAL_SECONDS, false),
		(60 * 60, false),
		(60 * 60 + 1, true),
		(24 * 60 * 60, true),
		(400 * 24 * 60 * 60, true),
		(i64::MAX - NOW, true),
	] {
		let ledger = HelperLedger {
			next_lookup: NOW.saturating_add(ahead),
			..ledger.clone()
		};
		assert_eq!(lookup_due_at(&ledger, &relay, NOW), due, "{ahead}");
	}
}

#[test]
fn a_clock_that_was_ahead_and_is_set_back_delays_no_lookup() {
	for answer in [
		LookupAnswer::Ready(FCM_TOKEN.to_owned()),
		LookupAnswer::Gone,
		LookupAnswer::Transient {
			retry_after_seconds: Some(i64::MAX),
		},
	] {
		let relay = TestRelay::new();
		let (mut ledger, _) = paired_ledger(&relay, HelperServer::Official);
		let ahead = NOW + 400 * 24 * 60 * 60;
		ledger
			.after_lookup(answer.clone(), &relay.kill_switch(), PROFILE, ahead)
			.unwrap();
		for back in [NOW, NOW + 24 * 60 * 60, ahead - 60 * 60 - 1] {
			assert!(lookup_due_at(&ledger, &relay, back), "{answer:?} {back}");
		}
		assert!(!lookup_due_at(&ledger, &relay, ahead), "{answer:?}");
	}
}

#[test]
fn a_lookup_waits_a_minute_to_an_hour_for_a_server_that_asks_for_it() {
	for (retry_after_seconds, waits) in [
		(None, 60),
		(Some(i64::MIN), 60),
		(Some(59), 60),
		(Some(61), 61),
		(Some(60 * 60), 60 * 60),
		(Some(60 * 60 + 1), 60 * 60),
		(Some(24 * 60 * 60), 60 * 60),
		(Some(i64::MAX), 60 * 60),
	] {
		let relay = TestRelay::new();
		let (mut ledger, _) = paired_ledger(&relay, HelperServer::Official);
		ledger
			.after_lookup(
				LookupAnswer::Transient {
					retry_after_seconds,
				},
				&relay.kill_switch(),
				PROFILE,
				NOW,
			)
			.unwrap();
		for (after, due) in [(0, false), (waits - 1, false), (waits, true)] {
			assert_eq!(
				lookup_due_at(&ledger, &relay, NOW + after),
				due,
				"{retry_after_seconds:?} {after}"
			);
		}
	}
}

#[test]
fn a_gone_lookup_sends_renew_and_pair_again_waits_for_a_day_without_an_answer()
{
	let relay = TestRelay::new();
	let (mut ledger, helper) = paired_ledger(&relay, HelperServer::Official);
	let effects = later(&mut ledger, &relay, LookupAnswer::Gone);
	let renew = only_link(&effects);
	assert_eq!(renew.route(), Route::Renew);
	assert_eq!(opened_request(renew, &helper.0)["n"], serde_json::json!(2));
	let first = NOW + LOOKUP_INTERVAL_SECONDS;
	let mut gone = |now: i64| {
		let due = ledger.lookup_due(&relay.ledger, now);
		assert_eq!(due, Some(enrollment()), "{}", now - first);
		ledger
			.after_lookup(
				LookupAnswer::Gone,
				&relay.kill_switch(),
				PROFILE,
				now,
			)
			.map(|effects| (effects.len(), ledger.view()))
			.unwrap()
	};
	assert_eq!(
		gone(first + LOOKUP_INTERVAL_SECONDS),
		(1, HelperView::Paired)
	);
	assert_eq!(
		gone(first + 2 * LOOKUP_INTERVAL_SECONDS),
		(0, HelperView::Paired)
	);
	assert_eq!(gone(first + 24 * 60 * 60 - 1), (1, HelperView::Paired));
	assert_eq!(gone(first + 25 * 60 * 60), (0, HelperView::PairAgain));
}

#[test]
fn turning_on_over_pair_again_keeps_a_stop_not_yet_told_and_the_new_pairing_ends_stopped(
) {
	for stop in [Stop::Unverified, Stop::Outdated] {
		for server in kinds_stopped_by(stop) {
			let relay = TestRelay::new();
			let (mut ledger, _) = paired_ledger(&relay, server.clone());
			later(&mut ledger, &relay, LookupAnswer::Gone);
			let first = NOW + LOOKUP_INTERVAL_SECONDS;
			let a_day_later = first + 25 * 60 * 60;
			for now in [
				first + LOOKUP_INTERVAL_SECONDS,
				first + 2 * LOOKUP_INTERVAL_SECONDS,
				first + 24 * 60 * 60 - 1,
				a_day_later,
			] {
				assert!(ledger.lookup_due(&relay.ledger, now).is_some());
				ledger
					.after_lookup(
						LookupAnswer::Gone,
						&relay.kill_switch(),
						PROFILE,
						now,
					)
					.unwrap();
			}
			assert_eq!(
				ledger.view(),
				HelperView::PairAgain,
				"{server:?} {stop:?}"
			);
			assert!(relay.paired(), "{server:?} {stop:?}");
			relay
				.store()
				.edit(vec![Edit::PutString {
					key: "stop".to_owned(),
					value: stop.wire().to_owned(),
				}])
				.unwrap();
			ledger
				.turn_on(server.clone(), None, &relay.kill_switch())
				.unwrap();
			assert!(!relay.paired(), "{server:?} {stop:?}");
			assert_eq!(relay.take_stop().unwrap(), Some(stop), "{server:?}");
			assert_eq!(relay.take_stop().unwrap(), None, "{server:?} {stop:?}");
			let (notice, view) = match stop {
				Stop::Outdated => {
					(Effect::OutdatedNotice, HelperView::Outdated)
				}
				Stop::Unverified | Stop::Damaged => {
					(Effect::StoppedNotice, HelperView::Stopped)
				}
			};
			assert_eq!(
				ledger.stopped_by(stop, a_day_later),
				[notice],
				"{server:?} {stop:?}"
			);
			assert!(
				ledger.stopped_by(stop, a_day_later).is_empty(),
				"{server:?} {stop:?}"
			);
			assert_eq!(ledger.view(), view, "{server:?} {stop:?}");
		}
	}
}

#[test]
fn a_rejected_lookup_asks_to_pair_again_without_renewing_and_drops_the_token() {
	for rejection in [LookupAnswer::Rejected, LookupAnswer::CredentialRejected]
	{
		let relay = TestRelay::new();
		let (mut ledger, _) = paired_ledger(&relay, HelperServer::Official);
		assert_eq!(
			later(&mut ledger, &relay, rejection),
			[Effect::GrindrToken(TokenChange::DeleteOrphans)]
		);
		assert_eq!(ledger.view(), HelperView::PairAgain);
		assert!(!relay.paired());
	}
}

#[test]
fn a_failed_security_check_stops_fast_mode_with_the_notice() {
	for server in both_kinds() {
		let relay = TestRelay::new();
		let (mut ledger, _) = paired_ledger(&relay, server.clone());
		assert_eq!(
			later(&mut ledger, &relay, LookupAnswer::Verification),
			[Effect::StoppedNotice],
			"{server:?}"
		);
		assert!(
			relay.phone.steps().contains(&Step::DeleteOrphansPromptly),
			"{server:?}"
		);
		assert!(!relay.paired(), "{server:?}");
		assert_eq!(ledger.view(), HelperView::Stopped, "{server:?}");
		assert_eq!(
			ledger
				.lookup_due(&relay.ledger, NOW + 10 * LOOKUP_INTERVAL_SECONDS),
			None,
			"{server:?}"
		);
		assert_eq!(relay.orphaned_records(), Default::default(), "{server:?}");
		assert_eq!(
			relay.take_stop().unwrap(),
			Some(Stop::Unverified),
			"{server:?}"
		);
	}
}

#[test]
fn an_unapproved_image_stops_fast_mode_with_the_update_notice() {
	let relay = TestRelay::new();
	let (mut ledger, helper) = paired_ledger(&relay, HelperServer::Official);
	assert_eq!(
		later(&mut ledger, &relay, LookupAnswer::Outdated),
		[Effect::OutdatedNotice]
	);
	assert!(relay.phone.steps().contains(&Step::DeleteOrphansPromptly));
	assert_eq!(ledger.view(), HelperView::Outdated);
	assert!(!relay.paired());
	assert_eq!(relay.orphaned_records(), Default::default());
	assert_eq!(relay.take_stop().unwrap(), Some(Stop::Outdated));
	assert_eq!(
		ledger.lookup_due(&relay.ledger, NOW + 10 * LOOKUP_INTERVAL_SECONDS),
		None
	);
	assert_eq!(
		ledger.receive(
			&answer(&helper, 2, paired(Some(FCM_TOKEN))),
			&relay.kill_switch(),
			PROFILE,
			NOW
		),
		Err(PairingError::UnexpectedAnswer)
	);
	let stored = ledger.to_stored();
	assert_eq!(HelperLedger::from_stored(&stored), Ok(ledger.clone()));
	let effects = ledger.turn_off(&relay.kill_switch()).unwrap();
	assert!(!effects
		.iter()
		.any(|effect| matches!(effect, Effect::Unenroll(_))));
}

#[test]
fn turning_on_after_an_unapproved_image_pairs_anew() {
	let relay = TestRelay::new();
	let (mut ledger, helper) = paired_ledger(&relay, HelperServer::Official);
	later(&mut ledger, &relay, LookupAnswer::Outdated);
	let effects = ledger
		.turn_on(HelperServer::Official, None, &relay.kill_switch())
		.unwrap();
	let Some(Effect::Open(pair)) = effects.last() else {
		panic!("no pair link in {effects:?}");
	};
	assert_ne!(helper_side(pair).0, helper.0);
	assert_eq!(ledger.view(), HelperView::Pairing);
}

#[test]
fn a_broken_answer_stops_fast_mode_with_the_notice() {
	for server in both_kinds() {
		let relay = TestRelay::new();
		let (mut ledger, helper) = paired_ledger(&relay, server.clone());
		assert_eq!(
			ledger.receive(
				&answer(&helper, 2, broken()),
				&relay.kill_switch(),
				PROFILE,
				NOW
			),
			Ok(vec![Effect::StoppedNotice]),
			"{server:?}"
		);
		assert!(
			relay.phone.steps().contains(&Step::DeleteOrphansPromptly),
			"{server:?}"
		);
		assert_eq!(ledger.view(), HelperView::Stopped, "{server:?}");
		assert!(!relay.paired(), "{server:?}");
		assert_eq!(relay.orphaned_records(), Default::default(), "{server:?}");
		assert_eq!(
			relay.take_stop().unwrap(),
			Some(Stop::Unverified),
			"{server:?}"
		);
	}
}

#[test]
fn a_refused_answer_asks_to_pair_again() {
	let relay = TestRelay::new();
	let (mut ledger, helper) = paired_ledger(&relay, HelperServer::Official);
	assert_eq!(
		ledger.receive(
			&answer(&helper, 2, AnswerMessage::Refused),
			&relay.kill_switch(),
			PROFILE,
			NOW
		),
		Ok(vec![])
	);
	assert_eq!(ledger.view(), HelperView::PairAgain);
}

#[test]
fn an_unpaired_answer_turns_fast_mode_off_and_forgets_the_pairing() {
	let relay = TestRelay::new();
	let (mut ledger, helper) = paired_ledger(&relay, HelperServer::Official);
	assert_eq!(
		ledger.receive(
			&answer(&helper, 2, AnswerMessage::Unpaired),
			&relay.kill_switch(),
			PROFILE,
			NOW
		),
		Ok(vec![Effect::GrindrToken(TokenChange::DeleteOrphans)])
	);
	assert_eq!(ledger.view(), HelperView::Off);
	assert_eq!(
		ledger,
		HelperLedger {
			next_lookup: ledger.next_lookup,
			..HelperLedger::new()
		}
	);
	assert!(!relay.paired());
	assert_eq!(
		ledger.lookup_due(&relay.ledger, NOW + LOOKUP_INTERVAL_SECONDS),
		None
	);
}

#[test]
fn turning_off_deletes_the_token_unenrolls_and_then_tells_the_helper() {
	let relay = TestRelay::new();
	let (mut ledger, helper) = paired_ledger(&relay, HelperServer::Official);
	let effects = ledger.turn_off(&relay.kill_switch()).unwrap();
	let [Effect::GrindrToken(TokenChange::DeleteOrphans), Effect::Unenroll(unenrolled), Effect::Open(forget)] =
		effects.as_slice()
	else {
		panic!("unexpected {effects:?}");
	};
	assert_eq!(unenrolled, &enrollment());
	assert_eq!(forget.route(), Route::Forget);
	assert_eq!(opened_request(forget, &helper.0)["n"], serde_json::json!(2));
	assert_eq!(ledger.view(), HelperView::Off);
	assert!(!relay.paired());
}

#[test]
fn turning_off_a_stopped_pairing_sends_its_server_nothing() {
	for server in both_kinds() {
		let relay = TestRelay::new();
		let (mut ledger, helper) = paired_ledger(&relay, server.clone());
		ledger
			.receive(
				&answer(&helper, 2, broken()),
				&relay.kill_switch(),
				PROFILE,
				NOW,
			)
			.unwrap();
		let effects = ledger.turn_off(&relay.kill_switch()).unwrap();
		assert!(
			!effects
				.iter()
				.any(|effect| matches!(effect, Effect::Unenroll(_))),
			"{server:?}"
		);
		let Some(Effect::Open(forget)) = effects.last() else {
			panic!("no forget link in {effects:?}");
		};
		assert_eq!(forget.route(), Route::Forget, "{server:?}");
	}
}

#[test]
fn pairing_again_deletes_the_old_token_before_the_new_pair_link() {
	let relay = TestRelay::new();
	let (mut ledger, helper) = paired_ledger(&relay, HelperServer::Official);
	ledger
		.receive(
			&answer(&helper, 2, AnswerMessage::Refused),
			&relay.kill_switch(),
			PROFILE,
			NOW,
		)
		.unwrap();
	let effects = ledger
		.turn_on(HelperServer::Official, None, &relay.kill_switch())
		.unwrap();
	let [Effect::GrindrToken(TokenChange::DeleteOrphans), Effect::Open(pair)] =
		effects.as_slice()
	else {
		panic!("unexpected {effects:?}");
	};
	assert_eq!(pair.route(), Route::Pair);
	assert_ne!(helper_side(pair).0, helper.0);
	assert!(!relay.paired());
	assert_eq!(ledger.view(), HelperView::Pairing);
}

#[test]
fn canceling_a_first_pairing_turns_fast_mode_off_and_a_replacement_keeps_the_pairing(
) {
	let relay = TestRelay::new();
	let (mut first, _) = turned_on(&relay, HelperServer::Official);
	first.cancel();
	assert_eq!(first, HelperLedger::new());
	let (mut ledger, _) = paired_ledger(&relay, HelperServer::Official);
	ledger
		.turn_on(HelperServer::Official, None, &relay.kill_switch())
		.unwrap();
	assert_eq!(ledger.view(), HelperView::Pairing);
	ledger.cancel();
	assert_eq!(ledger.view(), HelperView::Paired);
	assert!(relay.paired());
}

#[test]
fn a_lookup_token_that_changed_goes_to_the_registrar() {
	let relay = TestRelay::new();
	let (mut ledger, _) = paired_ledger(&relay, HelperServer::Official);
	assert_eq!(
		later(
			&mut ledger,
			&relay,
			LookupAnswer::Ready("fid:APA91bNew".to_owned())
		),
		[Effect::GrindrToken(TokenChange::Adopt(
			"fid:APA91bNew".to_owned()
		))]
	);
	let now = NOW + 2 * LOOKUP_INTERVAL_SECONDS;
	assert_eq!(
		ledger.after_lookup(
			LookupAnswer::Ready(FCM_TOKEN.to_owned()),
			&relay.kill_switch(),
			PROFILE,
			now
		),
		Ok(vec![])
	);
}

#[test]
fn the_ledger_comes_back_from_storage_as_it_was() {
	let relay = TestRelay::new();
	let (pairing, helper) = turned_on(&relay, HelperServer::Official);
	let mut waiting = pairing.clone();
	waiting
		.receive(
			&answer(&helper, 1, paired(None)),
			&relay.kill_switch(),
			PROFILE,
			NOW,
		)
		.unwrap();
	let mut renewing = waiting.clone();
	later(&mut renewing, &relay, LookupAnswer::Gone);
	let mut stopped = renewing.clone();
	stopped
		.receive(
			&answer(&helper, 2, broken()),
			&relay.kill_switch(),
			PROFILE,
			NOW,
		)
		.unwrap();
	let mut again = waiting.clone();
	later(&mut again, &relay, LookupAnswer::Rejected);
	for ledger in [
		HelperLedger::new(),
		pairing,
		waiting,
		renewing,
		stopped,
		again,
	] {
		let stored = ledger.to_stored();
		assert_eq!(HelperLedger::from_stored(&stored), Ok(ledger));
	}
}

#[test]
fn a_damaged_stored_ledger_is_refused() {
	let relay = TestRelay::new();
	let (ledger, _) = paired_ledger(&relay, HelperServer::Official);
	let stored = String::from_utf8(ledger.to_stored().to_vec()).unwrap();
	for damaged in [
		String::new(),
		"[]".to_owned(),
		stored.replace("\"v\":1", "\"v\":2"),
		stored.replace("\"ready\"", "\"pairing\""),
		stored.replace("\"received\":1", "\"received\":-1"),
		stored.replace("\"official\"", "\"elsewhere\""),
		stored.replace(
			&format!("\"setup\":\"{}\"", ledger.setup.unwrap().wire()),
			"\"setup\":\"soon\"",
		),
		stored.replace(
			&format!(
				"\"account\":\"{}\"",
				&stored[stored.find("\"account\":\"").unwrap() + 11..][..22]
			),
			"\"account\":\"short\"",
		),
	] {
		assert_eq!(
			HelperLedger::from_stored(damaged.as_bytes()),
			Err(PairingError::Stored),
			"{damaged}"
		);
	}
}

#[test]
fn a_pairing_stored_as_stopped_by_an_earlier_alarm_reads_as_stopped_by_a_failed_check(
) {
	for server in both_kinds() {
		let relay = TestRelay::new();
		let (mut ledger, helper) = paired_ledger(&relay, server.clone());
		ledger
			.receive(
				&answer(&helper, 2, broken()),
				&relay.kill_switch(),
				PROFILE,
				NOW,
			)
			.unwrap();
		let stored = String::from_utf8(ledger.to_stored().to_vec()).unwrap();
		let alarm =
			stored.replace("\"cause\":\"verification\"", "\"cause\":\"alarm\"");
		assert_ne!(alarm, stored, "{server:?}");
		let read = HelperLedger::from_stored(alarm.as_bytes()).unwrap();
		assert_eq!(read, ledger, "{server:?}");
		assert_eq!(read.view(), HelperView::Stopped, "{server:?}");
		assert_eq!(read.stopped(), Some(Stop::Unverified), "{server:?}");
	}
}

#[test]
fn a_broken_note_with_the_alarm_cause_of_an_earlier_helper_is_refused_and_changes_nothing(
) {
	for server in both_kinds() {
		let relay = TestRelay::new();
		let (mut ledger, helper) = paired_ledger(&relay, server.clone());
		let mut members = answer_members(&Answer {
			counter: 2,
			account: helper.1.clone(),
			message: broken(),
		});
		members.insert("cause".to_owned(), json!("alarm"));
		let alarm = raw_answer_link(
			&helper.0,
			&String::from_utf8(canonical(&Value::Object(members))).unwrap(),
		);
		let before = ledger.clone();
		assert_eq!(
			ledger.receive(&alarm, &relay.kill_switch(), PROFILE, NOW),
			Err(PairingError::Link(LinkError::Field(Field::Cause))),
			"{server:?}"
		);
		assert_eq!(ledger, before, "{server:?}");
		assert!(relay.paired(), "{server:?}");
		assert_eq!(relay.unfinished_stop(), None, "{server:?}");
		assert!(!relay.kill_switch().unfinished(), "{server:?}");
		assert_eq!(relay.take_stop().unwrap(), None, "{server:?}");
		assert_eq!(
			ledger.receive(
				&answer(&helper, 2, broken()),
				&relay.kill_switch(),
				PROFILE,
				NOW
			),
			Ok(vec![Effect::StoppedNotice]),
			"{server:?}"
		);
	}
}

#[derive(Debug, Clone, Copy)]
enum Failed {
	Check,
	Image,
	HelperNote,
}

impl Failed {
	const ALL: [Failed; 3] = [Failed::Check, Failed::Image, Failed::HelperNote];

	fn recorded(self) -> Stop {
		match self {
			Failed::Image => Stop::Outdated,
			Failed::Check | Failed::HelperNote => Stop::Unverified,
		}
	}

	fn on_each_kind() -> Vec<(HelperServer, Failed)> {
		Failed::ALL
			.into_iter()
			.flat_map(|failed| {
				kinds_stopped_by(failed.recorded())
					.into_iter()
					.map(move |server| (server, failed))
			})
			.collect()
	}
}

fn stopping(
	relay: &TestRelay,
	ledger: &mut HelperLedger,
	helper: &Helper,
	failed: Failed,
) -> Vec<Effect> {
	match failed {
		Failed::Check => later(ledger, relay, LookupAnswer::Verification),
		Failed::Image => later(ledger, relay, LookupAnswer::Outdated),
		Failed::HelperNote => ledger
			.receive(
				&answer(helper, 2, broken()),
				&relay.kill_switch(),
				PROFILE,
				NOW,
			)
			.unwrap(),
	}
}

#[test]
fn a_stop_the_phone_cannot_finish_stays_on_record_until_it_settles() {
	for (server, stop) in Failed::on_each_kind() {
		let relay = TestRelay::new();
		let (mut ledger, helper) = paired_ledger(&relay, server.clone());
		relay.phone.get_stuck(true);
		stopping(&relay, &mut ledger, &helper, stop);
		let recorded = stop.recorded();
		assert_eq!(
			relay.unfinished_stop(),
			Some(recorded),
			"{server:?} {stop:?}"
		);
		assert!(relay.kill_switch().unfinished(), "{server:?} {stop:?}");
		assert_eq!(relay.phone.retries(), [None], "{server:?} {stop:?}");
		assert_eq!(relay.take_stop().unwrap(), None, "{server:?} {stop:?}");
		relay.phone.get_stuck(false);
		assert!(relay.kill_switch().settled(), "{server:?} {stop:?}");
		assert_eq!(relay.unfinished_stop(), None, "{server:?} {stop:?}");
		assert!(!relay.paired(), "{server:?} {stop:?}");
		assert_eq!(
			relay.orphaned_records(),
			Default::default(),
			"{server:?} {stop:?}"
		);
		assert_eq!(
			relay.take_stop().unwrap(),
			Some(recorded),
			"{server:?} {stop:?}"
		);
	}
}

#[test]
fn a_stop_found_in_the_relay_ledger_shows_a_paired_helper_as_stopped_once() {
	for (stop, view, notice) in [
		(Stop::Damaged, HelperView::Damaged, Effect::DamagedNotice),
		(Stop::Unverified, HelperView::Stopped, Effect::StoppedNotice),
		(Stop::Outdated, HelperView::Outdated, Effect::OutdatedNotice),
	] {
		for server in kinds_stopped_by(stop) {
			let relay = TestRelay::new();
			let (mut ledger, _) = paired_ledger(&relay, server.clone());
			assert_eq!(
				ledger.stopped_by(stop, NOW),
				[notice.clone()],
				"{server:?} {stop:?}"
			);
			assert_eq!(ledger.view(), view, "{server:?} {stop:?}");
			assert_eq!(ledger.stopped_by(stop, NOW), [], "{server:?} {stop:?}");
			assert_eq!(
				ledger.lookup_due(
					&relay.ledger,
					NOW + 10 * LOOKUP_INTERVAL_SECONDS
				),
				None,
				"{server:?} {stop:?}"
			);
			let stored = ledger.to_stored();
			assert_eq!(
				HelperLedger::from_stored(&stored),
				Ok(ledger.clone()),
				"{server:?} {stop:?}"
			);
		}
	}
}

#[test]
fn a_stop_found_in_the_relay_ledger_leaves_a_helper_that_was_never_paired_alone(
) {
	for server in both_kinds() {
		let relay = TestRelay::new();
		let mut off = HelperLedger::new();
		assert_eq!(off.stopped_by(Stop::Damaged, NOW), [], "{server:?}");
		assert_eq!(off, HelperLedger::new(), "{server:?}");
		let (mut pairing, _) = turned_on(&relay, server.clone());
		let before = pairing.clone();
		assert_eq!(pairing.stopped_by(Stop::Damaged, NOW), [], "{server:?}");
		assert_eq!(pairing, before, "{server:?}");
		assert_eq!(pairing.view(), HelperView::Pairing, "{server:?}");
	}
}

#[test]
fn a_stop_found_in_the_relay_ledger_forgets_a_token_still_awaited() {
	for server in both_kinds() {
		let relay = TestRelay::new();
		let (mut ledger, helper) = turned_on(&relay, server.clone());
		ledger
			.receive(
				&answer(&helper, 1, paired(None)),
				&relay.kill_switch(),
				PROFILE,
				NOW,
			)
			.unwrap();
		ledger.stopped_by(Stop::Damaged, NOW);
		assert_eq!(
			ledger.lookup_due(&relay.ledger, NOW + LOOKUP_INTERVAL_SECONDS),
			None,
			"{server:?}"
		);
		assert_eq!(ledger.awaiting_token, None, "{server:?}");
	}
}

#[test]
fn an_abort_cancels_the_pairing_it_started_and_refuses_its_paired_answer() {
	let relay = TestRelay::new();
	let (mut ledger, helper) = turned_on(&relay, HelperServer::Official);
	let setup = ledger.setup().unwrap();
	assert!(ledger.abort_setup(setup));
	assert_eq!(ledger.view(), HelperView::Off);
	assert_eq!(ledger.setup(), None);
	assert!(ledger
		.receive(
			&answer(&helper, 1, paired(Some(FCM_TOKEN))),
			&relay.kill_switch(),
			PROFILE,
			NOW,
		)
		.is_err());
	assert!(!relay.paired());
}

#[test]
fn an_abort_drops_a_token_the_pairing_still_waited_for() {
	let relay = TestRelay::new();
	let (mut ledger, helper) = turned_on(&relay, HelperServer::Official);
	ledger
		.receive(
			&answer(&helper, 1, paired(None)),
			&relay.kill_switch(),
			PROFILE,
			NOW,
		)
		.unwrap();
	let setup = ledger.setup().unwrap();
	assert!(ledger.abort_setup(setup));
	assert_eq!(
		ledger.lookup_due(&relay.ledger, NOW + LOOKUP_INTERVAL_SECONDS),
		None
	);
	assert_eq!(
		ledger.after_lookup(
			LookupAnswer::Ready(FCM_TOKEN.to_owned()),
			&relay.kill_switch(),
			PROFILE,
			NOW + LOOKUP_INTERVAL_SECONDS,
		),
		Ok(vec![])
	);
	assert!(!relay.paired());
}

#[test]
fn an_abort_of_another_setup_leaves_this_one_alone() {
	let relay = TestRelay::new();
	let (mut aborted, _) = turned_on(&relay, HelperServer::Official);
	let (mut ledger, helper) = turned_on(&relay, HelperServer::Official);
	let earlier = aborted.setup().unwrap();
	assert_ne!(Some(earlier), ledger.setup());
	assert!(aborted.abort_setup(earlier));
	assert!(!ledger.abort_setup(earlier));
	assert_eq!(ledger.view(), HelperView::Pairing);
	ledger
		.receive(
			&answer(&helper, 1, paired(Some(FCM_TOKEN))),
			&relay.kill_switch(),
			PROFILE,
			NOW,
		)
		.unwrap();
	assert!(relay.paired());
}

#[test]
fn an_abort_keeps_the_pairing_a_replacement_was_meant_to_take_over() {
	let relay = TestRelay::new();
	let (mut ledger, _) = paired_ledger(&relay, HelperServer::Official);
	let effects = ledger
		.turn_on(HelperServer::Official, None, &relay.kill_switch())
		.unwrap();
	let replacement = helper_side(only_link(&effects));
	let setup = ledger.setup().unwrap();
	assert!(ledger.abort_setup(setup));
	assert_eq!(ledger.view(), HelperView::Paired);
	assert!(ledger
		.receive(
			&answer(&replacement, 1, paired(Some("fid:APA91bNew"))),
			&relay.kill_switch(),
			PROFILE,
			NOW + 10,
		)
		.is_err());
	assert_eq!(relay.fcm_token().as_deref(), Some(FCM_TOKEN));
}

#[test]
fn a_finished_pairing_has_no_setup_left_to_abort() {
	let relay = TestRelay::new();
	let (mut ledger, _) = paired_ledger(&relay, HelperServer::Official);
	let finished = ledger.setup.unwrap();
	assert_eq!(ledger.setup(), None);
	let before = ledger.clone();
	assert!(!ledger.abort_setup(finished));
	assert_eq!(ledger, before);
	assert_eq!(ledger.view(), HelperView::Paired);
}

#[test]
fn turning_off_a_damaged_pairing_sends_its_server_nothing() {
	for server in both_kinds() {
		let relay = TestRelay::new();
		let (mut ledger, _) = paired_ledger(&relay, server.clone());
		ledger.stopped_by(Stop::Damaged, NOW);
		let effects = ledger.turn_off(&relay.kill_switch()).unwrap();
		assert!(
			!effects
				.iter()
				.any(|effect| matches!(effect, Effect::Unenroll(_))),
			"{server:?}"
		);
		assert_eq!(ledger.view(), HelperView::Off, "{server:?}");
	}
}

#[test]
fn every_turn_on_starts_a_setup_of_its_own() {
	let relay = TestRelay::new();
	let (mut ledger, _) = turned_on(&relay, HelperServer::Official);
	let first = ledger.setup().unwrap();
	ledger.cancel();
	ledger
		.turn_on(HelperServer::Official, None, &relay.kill_switch())
		.unwrap();
	let second = ledger.setup().unwrap();
	assert_ne!(first, second);
	assert!(!ledger.abort_setup(first));
	assert_eq!(ledger.view(), HelperView::Pairing);
}

#[test]
fn a_setup_id_reads_back_only_from_its_own_wire_form() {
	let setup = SetupId::generate().unwrap();
	assert_eq!(SetupId::of_wire(&setup.wire()), Some(setup));
	for wire in [
		"",
		"0",
		"00000000000000000",
		"000000000000000g",
		"ABCDEF0123456789",
	] {
		assert_eq!(SetupId::of_wire(wire), None, "{wire}");
	}
}

#[test]
fn a_stopped_pairing_names_the_stop_its_relay_needs() {
	for (stop, named) in [
		(Stop::Unverified, Stop::Unverified),
		(Stop::Outdated, Stop::Outdated),
		(Stop::Damaged, Stop::Damaged),
	] {
		for server in kinds_stopped_by(stop) {
			let relay = TestRelay::new();
			let (mut ledger, _) = paired_ledger(&relay, server.clone());
			assert_eq!(ledger.stopped(), None);
			assert!(ledger.has_account());
			ledger.stopped_by(stop, NOW);
			assert_eq!(ledger.stopped(), Some(named), "{server:?} {stop:?}");
		}
	}
	let relay = TestRelay::new();
	let (pairing, _) = turned_on(&relay, HelperServer::Official);
	assert!(!pairing.has_account());
	assert_eq!(pairing.stopped(), None);
	assert!(!HelperLedger::new().has_account());
}

fn put_off(retry_after_seconds: Option<i64>) -> AnswerMessage {
	AnswerMessage::Later {
		retry_after_seconds,
	}
}

#[test]
fn a_later_answer_puts_off_the_next_renewal_and_touches_nothing_else() {
	for token in [Some(FCM_TOKEN), None] {
		let relay = TestRelay::new();
		let (mut ledger, helper) = turned_on(&relay, HelperServer::Official);
		ledger
			.receive(
				&answer(&helper, 1, paired(token)),
				&relay.kill_switch(),
				PROFILE,
				NOW,
			)
			.unwrap();
		later(&mut ledger, &relay, LookupAnswer::Gone);
		let before = ledger.clone();
		let enrolled = relay.enrollment();
		let answered = NOW + LOOKUP_INTERVAL_SECONDS + 10;
		assert_eq!(
			ledger.receive(
				&answer(&helper, 2, put_off(Some(60 * 60))),
				&relay.kill_switch(),
				PROFILE,
				answered
			),
			Ok(vec![])
		);
		assert_eq!(ledger.view(), HelperView::Paired);
		assert_eq!(ledger.next_lookup, before.next_lookup);
		assert_eq!(ledger.awaiting_token, before.awaiting_token);
		assert_eq!(ledger.setup, before.setup);
		assert_eq!(relay.enrollment(), enrolled);
		assert_eq!(relay.phone.steps(), []);
		for (after, links) in [(60 * 60 - 1, 0), (60 * 60, 1)] {
			let effects = ledger
				.after_lookup(
					LookupAnswer::Gone,
					&relay.kill_switch(),
					PROFILE,
					answered + after,
				)
				.unwrap();
			assert_eq!(effects.len(), links, "{token:?} {after}");
		}
	}
}

#[test]
fn a_later_answer_never_revives_a_stopped_pairing() {
	for (server, stop) in Failed::on_each_kind() {
		let relay = TestRelay::new();
		let (mut ledger, helper) = paired_ledger(&relay, server.clone());
		stopping(&relay, &mut ledger, &helper, stop);
		let before = ledger.clone();
		assert_eq!(
			ledger.receive(
				&answer(&helper, 3, put_off(None)),
				&relay.kill_switch(),
				PROFILE,
				NOW
			),
			Err(PairingError::UnexpectedAnswer),
			"{server:?} {stop:?}"
		);
		assert_eq!(ledger, before, "{server:?} {stop:?}");
		assert!(!relay.paired(), "{server:?} {stop:?}");
	}
}

#[test]
fn a_failed_check_or_an_unapproved_image_forgets_a_token_still_awaited() {
	for (server, looked_up) in [
		(HelperServer::Official, LookupAnswer::Verification),
		(
			HelperServer::Custom(custom_server()),
			LookupAnswer::Verification,
		),
		(HelperServer::Official, LookupAnswer::Outdated),
	] {
		let relay = TestRelay::new();
		let (mut ledger, helper) = turned_on(&relay, server.clone());
		ledger
			.receive(
				&answer(&helper, 1, paired(None)),
				&relay.kill_switch(),
				PROFILE,
				NOW,
			)
			.unwrap();
		assert!(ledger.awaiting_token.is_some(), "{server:?} {looked_up:?}");
		later(&mut ledger, &relay, looked_up.clone());
		assert_eq!(ledger.awaiting_token, None, "{server:?} {looked_up:?}");
		let stored = ledger.to_stored();
		assert_eq!(
			HelperLedger::from_stored(&stored),
			Ok(ledger),
			"{server:?} {looked_up:?}"
		);
	}
}

#[test]
fn turning_on_again_while_a_stop_is_unfinished_forgets_the_stopped_pairing_first(
) {
	for (server, stop) in Failed::on_each_kind() {
		let relay = TestRelay::new();
		let (mut ledger, helper) = paired_ledger(&relay, server.clone());
		relay.phone.get_stuck(true);
		stopping(&relay, &mut ledger, &helper, stop);
		assert!(relay.paired(), "{server:?} {stop:?}");
		ledger
			.turn_on(server.clone(), None, &relay.kill_switch())
			.unwrap();
		assert!(!relay.paired(), "{server:?} {stop:?}");
		assert_eq!(ledger.view(), HelperView::Pairing, "{server:?} {stop:?}");
		assert_eq!(
			relay.orphaned_records(),
			Default::default(),
			"{server:?} {stop:?}"
		);
	}
}

#[test]
fn turning_off_while_a_stop_is_unfinished_sends_its_server_nothing() {
	for (server, stop) in Failed::on_each_kind() {
		let relay = TestRelay::new();
		let (mut ledger, helper) = paired_ledger(&relay, server.clone());
		relay.phone.get_stuck(true);
		stopping(&relay, &mut ledger, &helper, stop);
		assert!(relay.paired(), "{server:?} {stop:?}");
		let effects = ledger.turn_off(&relay.kill_switch()).unwrap();
		assert!(
			!effects
				.iter()
				.any(|effect| matches!(effect, Effect::Unenroll(_))),
			"{server:?} {stop:?}"
		);
		assert!(!relay.paired(), "{server:?} {stop:?}");
	}
}

fn renewal_stored(ledger: &HelperLedger) -> serde_json::Value {
	let mut stored: serde_json::Value =
		serde_json::from_slice(&ledger.to_stored()).unwrap();
	let pairing = stored["pairing"].as_object_mut().unwrap();
	pairing["current"].as_object_mut().unwrap().remove("sent");
	stored["pairing"].take()
}

fn gone_then_not_opened(
	ledger: &mut HelperLedger,
	relay: &TestRelay,
	why: NotOpened,
	now: i64,
) -> SealedLink {
	let before = ledger.clone();
	let effects = ledger
		.after_lookup(LookupAnswer::Gone, &relay.kill_switch(), PROFILE, now)
		.unwrap();
	ledger.renewal_not_opened(&before, why, now);
	only_link(&effects).clone()
}

#[test]
fn a_renewal_not_opened_behind_or_without_the_helper_leaves_the_pairing_as_it_was(
) {
	for why in [NotOpened::NotInFront, NotOpened::HelperMissing] {
		for renewing in [false, true] {
			let relay = TestRelay::new();
			let (mut ledger, _) = paired_ledger(&relay, HelperServer::Official);
			let mut now = NOW + LOOKUP_INTERVAL_SECONDS;
			if renewing {
				later(&mut ledger, &relay, LookupAnswer::Gone);
				now += LOOKUP_INTERVAL_SECONDS;
			}
			let before = ledger.clone();
			for _ in 0..9 {
				gone_then_not_opened(&mut ledger, &relay, why, now);
				assert_eq!(renewal_stored(&ledger), renewal_stored(&before));
				assert!(relay.paired());
				assert_eq!(relay.phone.steps(), []);
				now += 24 * 60 * 60;
			}
			assert_eq!(ledger.view(), HelperView::Paired);
			assert_eq!(
				ledger.helper_missing(),
				why == NotOpened::HelperMissing
			);
		}
	}
}

#[test]
fn a_renewal_not_opened_while_not_in_front_is_looked_up_again_after_a_minute() {
	for (why, waits) in [
		(NotOpened::NotInFront, LOOKUP_RETRY_SECONDS),
		(NotOpened::HelperMissing, LOOKUP_INTERVAL_SECONDS),
		(NotOpened::Declined, LOOKUP_INTERVAL_SECONDS),
	] {
		let relay = TestRelay::new();
		let (mut ledger, _) = paired_ledger(&relay, HelperServer::Official);
		let now = NOW + LOOKUP_INTERVAL_SECONDS;
		gone_then_not_opened(&mut ledger, &relay, why, now);
		assert!(!lookup_due_at(&ledger, &relay, now), "{why:?}");
		assert!(!lookup_due_at(&ledger, &relay, now + waits - 1), "{why:?}");
		assert!(lookup_due_at(&ledger, &relay, now + waits), "{why:?}");
	}
}

#[test]
fn a_declined_renewal_spaces_out_and_never_counts_as_unanswered() {
	let relay = TestRelay::new();
	let (mut ledger, _) = paired_ledger(&relay, HelperServer::Official);
	let mut now = NOW + LOOKUP_INTERVAL_SECONDS;
	for (tries, minutes) in
		[15, 30, 60, 120, 240, 240, 240].into_iter().enumerate()
	{
		gone_then_not_opened(&mut ledger, &relay, NotOpened::Declined, now);
		assert_eq!(
			renewal_stored(&ledger)["renewal"],
			serde_json::json!({
				"tries": tries + 1,
				"nextTry": now + minutes * 60,
			})
		);
		assert_eq!(
			renewal_stored(&ledger)["status"],
			serde_json::json!({ "renewing": 0 })
		);
		now += minutes * 60;
	}
	assert!(!ledger.helper_missing());
	assert!(relay.paired());
}

#[test]
fn a_declined_renewal_keeps_the_unanswered_ones_before_it() {
	let relay = TestRelay::new();
	let (mut ledger, _) = paired_ledger(&relay, HelperServer::Official);
	later(&mut ledger, &relay, LookupAnswer::Gone);
	let since = NOW + LOOKUP_INTERVAL_SECONDS;
	let second = since + LOOKUP_INTERVAL_SECONDS;
	gone_then_not_opened(&mut ledger, &relay, NotOpened::Declined, second);
	let stored = renewal_stored(&ledger);
	assert_eq!(stored["status"], serde_json::json!({ "renewing": 1 }));
	assert_eq!(
		stored["renewal"],
		serde_json::json!({
			"tries": 2,
			"nextTry": second + 30 * 60,
			"since": since,
		})
	);
}

#[test]
fn a_link_that_was_not_opened_never_lends_its_number_to_the_next_one() {
	for why in [
		NotOpened::NotInFront,
		NotOpened::HelperMissing,
		NotOpened::Declined,
	] {
		let relay = TestRelay::new();
		let (mut ledger, helper) =
			paired_ledger(&relay, HelperServer::Official);
		for number in 2..5 {
			let now = NOW + i64::from(number) * 24 * 60 * 60;
			let link = gone_then_not_opened(&mut ledger, &relay, why, now);
			assert_eq!(
				opened_request(&link, &helper.0)["n"],
				serde_json::json!(number)
			);
		}
	}
}

#[test]
fn nothing_paired_has_no_renewal_to_take_back() {
	for why in [
		NotOpened::NotInFront,
		NotOpened::HelperMissing,
		NotOpened::Declined,
	] {
		let relay = TestRelay::new();
		let (paired, _) = paired_ledger(&relay, HelperServer::Official);
		let mut off = HelperLedger::new();
		off.renewal_not_opened(&paired, why, NOW);
		assert_eq!(off, HelperLedger::new(), "{why:?}");
	}
}

#[test]
fn a_missing_helper_is_noted_beside_the_pairing_and_comes_back_from_storage() {
	let relay = TestRelay::new();
	let (mut ledger, _) = paired_ledger(&relay, HelperServer::Official);
	later(&mut ledger, &relay, LookupAnswer::Gone);
	let before = ledger.clone();
	assert!(!ledger.helper_missing());
	ledger.note_helper_missing(true);
	assert!(ledger.helper_missing());
	assert_eq!(ledger.view(), HelperView::Paired);
	assert_eq!(ledger.pairing, before.pairing);
	assert_eq!(
		HelperLedger::from_stored(&ledger.to_stored()),
		Ok(ledger.clone())
	);
	ledger.note_helper_missing(false);
	assert_eq!(ledger, before);
	assert_eq!(ledger.to_stored(), before.to_stored());
}

#[test]
fn a_missing_helper_stored_as_anything_but_true_is_not_missing() {
	let relay = TestRelay::new();
	let (mut ledger, _) = paired_ledger(&relay, HelperServer::Official);
	let found = ledger.clone();
	ledger.note_helper_missing(true);
	let stored = String::from_utf8(ledger.to_stored().to_vec()).unwrap();
	assert!(stored.contains("\"helperMissing\":true"));
	for value in ["false", "null", "1", "\"true\"", "[]"] {
		let damaged = stored.replace(
			"\"helperMissing\":true",
			&format!("\"helperMissing\":{value}"),
		);
		assert_eq!(
			HelperLedger::from_stored(damaged.as_bytes()),
			Ok(found.clone()),
			"{value}"
		);
	}
}

#[test]
fn nothing_is_missing_once_nothing_is_paired() {
	let relay = TestRelay::new();
	let mut off = HelperLedger::new();
	off.note_helper_missing(true);
	assert_eq!(off, HelperLedger::new());

	let (mut ledger, _) = paired_ledger(&relay, HelperServer::Official);
	ledger.note_helper_missing(true);
	ledger.turn_off(&relay.kill_switch()).unwrap();
	assert!(!ledger.helper_missing());

	let (mut ledger, helper) = paired_ledger(&relay, HelperServer::Official);
	ledger.note_helper_missing(true);
	ledger
		.receive(
			&answer(&helper, 2, AnswerMessage::Unpaired),
			&relay.kill_switch(),
			PROFILE,
			NOW,
		)
		.unwrap();
	assert!(!ledger.helper_missing());

	let (mut first, _) = turned_on(&relay, HelperServer::Official);
	first.note_helper_missing(true);
	first.cancel();
	assert_eq!(first, HelperLedger::new());
}

#[test]
fn a_server_without_the_stable_label_pauses_the_relay_and_a_passing_lookup_resumes_it(
) {
	let relay = TestRelay::new();
	let (mut ledger, _) = paired_ledger(&relay, HelperServer::Official);

	let effects = later(&mut ledger, &relay, LookupAnswer::Paused);

	assert!(effects.is_empty());
	assert!(relay.ledger.paused());
	assert!(relay.ledger.paired());
	assert_eq!(ledger.view(), HelperView::Paired);
	assert_eq!(
		ledger.lookup_due(&relay.ledger, NOW + 2 * LOOKUP_INTERVAL_SECONDS - 1),
		None
	);

	ledger
		.after_lookup(
			LookupAnswer::Ready(FCM_TOKEN.to_owned()),
			&relay.kill_switch(),
			PROFILE,
			NOW + 2 * LOOKUP_INTERVAL_SECONDS,
		)
		.unwrap();

	assert!(!relay.ledger.paused());
	assert_eq!(ledger.view(), HelperView::Paired);
}

#[test]
fn a_lookup_that_fails_without_passing_the_check_keeps_a_pause() {
	let relay = TestRelay::new();
	let (mut ledger, _) = paired_ledger(&relay, HelperServer::Official);
	later(&mut ledger, &relay, LookupAnswer::Paused);

	ledger
		.after_lookup(
			LookupAnswer::Transient {
				retry_after_seconds: None,
			},
			&relay.kill_switch(),
			PROFILE,
			NOW + 2 * LOOKUP_INTERVAL_SECONDS,
		)
		.unwrap();

	assert!(relay.ledger.paused());
}
