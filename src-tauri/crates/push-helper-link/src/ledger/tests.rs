use relay_protocol::{Credential, Enrollment, Ledger, Stop};

use super::{
	Effect, HelperLedger, HelperView, LookupAnswer, TokenChange,
	LOOKUP_INTERVAL_SECONDS, LOOKUP_RETRY_SECONDS,
};
use crate::answer::{
	Answer, AnswerMessage, Broken, BrokenCause, EnrollmentState, Paired,
};
use crate::error::{CounterError, LinkError, PairingError};
use crate::key::{AccountTag, PairingKey};
use crate::link::{read_link, Route, SealedLink};
use crate::seal::Nonce;
use crate::server::HelperServer;
use crate::test_support::{
	answer_link, opened_request, relay_key, relay_ledger, MemoryStore, APP_KEY,
	FCM_TOKEN, P256DH,
};

const PROFILE: &str = "1234";
const NOW: i64 = 1_795_000_000;

type Helper = (PairingKey, AccountTag);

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

fn turned_on(relay: &Ledger<MemoryStore>) -> (HelperLedger, Helper) {
	let mut ledger = HelperLedger::new();
	let effects = ledger.turn_on(HelperServer::Official, None, relay).unwrap();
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

fn paired_ledger(relay: &Ledger<MemoryStore>) -> (HelperLedger, Helper) {
	let (mut ledger, helper) = turned_on(relay);
	ledger
		.receive(
			&answer(&helper, 1, paired(Some(FCM_TOKEN))),
			relay,
			PROFILE,
			NOW,
		)
		.unwrap();
	(ledger, helper)
}

fn later(
	ledger: &mut HelperLedger,
	relay: &Ledger<MemoryStore>,
	answer: LookupAnswer,
) -> Vec<Effect> {
	let now = NOW + LOOKUP_INTERVAL_SECONDS;
	assert!(ledger.lookup_due(relay, now).is_some());
	ledger.after_lookup(answer, relay, PROFILE, now).unwrap()
}

#[test]
fn turning_on_sends_a_pair_link_and_shows_pairing() {
	let relay = relay_ledger();
	let mut ledger = HelperLedger::new();
	assert_eq!(ledger.view(), HelperView::Off);
	let effects = ledger
		.turn_on(HelperServer::Official, None, &relay)
		.unwrap();
	assert_eq!(only_link(&effects).route(), Route::Pair);
	assert_eq!(ledger.view(), HelperView::Pairing);
	assert_eq!(ledger.lookup_due(&relay, NOW), None);
}

#[test]
fn a_paired_answer_with_a_token_commits_the_relay_ledger_and_registers_it() {
	let relay = relay_ledger();
	let (mut ledger, helper) = turned_on(&relay);
	let effects = ledger
		.receive(
			&answer(&helper, 1, paired(Some(FCM_TOKEN))),
			&relay,
			PROFILE,
			NOW,
		)
		.unwrap();
	assert_eq!(effects, [Effect::GrindrToken(TokenChange::Register)]);
	assert_eq!(ledger.view(), HelperView::Paired);
	assert_eq!(relay.enrollment(), Some(enrollment()));
	assert_eq!(relay.fcm_token().as_deref(), Some(FCM_TOKEN));
	assert_eq!(relay.profile_id().as_deref(), Some(PROFILE));
	assert_eq!(relay.instance().as_deref(), Some("official"));
	assert_eq!(relay.relay_key(), Some(relay_key()));
}

#[test]
fn a_paired_answer_without_a_token_waits_for_the_lookup_to_commit() {
	let relay = relay_ledger();
	let (mut ledger, helper) = turned_on(&relay);
	let effects = ledger
		.receive(&answer(&helper, 1, paired(None)), &relay, PROFILE, NOW)
		.unwrap();
	assert_eq!(effects, []);
	assert!(!relay.paired());
	assert_eq!(
		ledger.lookup_due(&relay, NOW + LOOKUP_INTERVAL_SECONDS),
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
	let relay = relay_ledger();
	let (mut ledger, helper) = turned_on(&relay);
	let stranger = (helper.0.clone(), AccountTag::generate().unwrap());
	assert_eq!(
		ledger.receive(
			&answer(&stranger, 1, paired(Some(FCM_TOKEN))),
			&relay,
			PROFILE,
			NOW
		),
		Err(PairingError::AccountMismatch)
	);
	let foreign = (PairingKey::generate().unwrap(), helper.1.clone());
	assert_eq!(
		ledger.receive(
			&answer(&foreign, 1, paired(Some(FCM_TOKEN))),
			&relay,
			PROFILE,
			NOW
		),
		Err(PairingError::Link(LinkError::CannotOpen))
	);
	assert!(!relay.paired());
	assert_eq!(ledger.view(), HelperView::Pairing);
	let first = answer(&helper, 1, paired(Some(FCM_TOKEN)));
	ledger.receive(&first, &relay, PROFILE, NOW).unwrap();
	assert_eq!(
		ledger.receive(&first, &relay, PROFILE, NOW),
		Err(PairingError::Counter(CounterError::Replayed))
	);
	assert_eq!(
		ledger.receive(&answer(&foreign, 2, broken()), &relay, PROFILE, NOW),
		Err(PairingError::Link(LinkError::CannotOpen))
	);
	assert_eq!(
		ledger.receive(&answer(&helper, 1, broken()), &relay, PROFILE, NOW),
		Err(PairingError::Counter(CounterError::Replayed))
	);
	assert!(relay.paired());
	assert_eq!(ledger.view(), HelperView::Paired);
}

#[test]
fn lookups_run_at_most_every_15_minutes_and_a_failed_one_soon_again() {
	let relay = relay_ledger();
	let (mut ledger, _) = paired_ledger(&relay);
	assert_eq!(ledger.lookup_due(&relay, NOW), None);
	assert_eq!(
		ledger.lookup_due(&relay, NOW + LOOKUP_INTERVAL_SECONDS - 1),
		None
	);
	let first = NOW + LOOKUP_INTERVAL_SECONDS;
	assert_eq!(ledger.lookup_due(&relay, first), Some(enrollment()));
	ledger
		.after_lookup(
			LookupAnswer::Transient {
				retry_after_seconds: None,
			},
			&relay,
			PROFILE,
			first,
		)
		.unwrap();
	assert_eq!(
		ledger.lookup_due(&relay, first + LOOKUP_RETRY_SECONDS - 1),
		None
	);
	let second = first + LOOKUP_RETRY_SECONDS;
	assert!(ledger.lookup_due(&relay, second).is_some());
	ledger
		.after_lookup(
			LookupAnswer::Transient {
				retry_after_seconds: Some(600),
			},
			&relay,
			PROFILE,
			second,
		)
		.unwrap();
	assert_eq!(ledger.lookup_due(&relay, second + 599), None);
	let third = second + 600;
	ledger
		.after_lookup(LookupAnswer::Registering, &relay, PROFILE, third)
		.unwrap();
	assert_eq!(
		ledger.lookup_due(&relay, third + LOOKUP_INTERVAL_SECONDS - 1),
		None
	);
	assert!(ledger
		.lookup_due(&relay, third + LOOKUP_INTERVAL_SECONDS)
		.is_some());
}

#[test]
fn a_gone_lookup_sends_renew_and_the_next_one_asks_to_pair_again() {
	let relay = relay_ledger();
	let (mut ledger, helper) = paired_ledger(&relay);
	let effects = later(&mut ledger, &relay, LookupAnswer::Gone);
	let renew = only_link(&effects);
	assert_eq!(renew.route(), Route::Renew);
	assert_eq!(opened_request(renew, &helper.0)["n"], serde_json::json!(2));
	assert_eq!(ledger.view(), HelperView::Paired);
	let now = NOW + 2 * LOOKUP_INTERVAL_SECONDS;
	assert_eq!(
		ledger.after_lookup(LookupAnswer::Gone, &relay, PROFILE, now),
		Ok(vec![])
	);
	assert_eq!(ledger.view(), HelperView::PairAgain);
}

#[test]
fn a_rejected_lookup_asks_to_pair_again_without_renewing_and_drops_the_token() {
	for rejection in [LookupAnswer::Rejected, LookupAnswer::CredentialRejected]
	{
		let relay = relay_ledger();
		let (mut ledger, _) = paired_ledger(&relay);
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
	let relay = relay_ledger();
	let (mut ledger, _) = paired_ledger(&relay);
	assert_eq!(
		later(&mut ledger, &relay, LookupAnswer::Verification),
		[
			Effect::GrindrToken(TokenChange::DeleteOrphans),
			Effect::StoppedNotice
		]
	);
	assert_eq!(ledger.view(), HelperView::Stopped);
	assert_eq!(
		ledger.lookup_due(&relay, NOW + 10 * LOOKUP_INTERVAL_SECONDS),
		None
	);
	assert_eq!(relay.orphaned_records(), Default::default());
	assert_eq!(relay.take_stop().unwrap(), Some(Stop::Unverified));
}

#[test]
fn an_unapproved_image_stops_fast_mode_with_the_update_notice() {
	let relay = relay_ledger();
	let (mut ledger, helper) = paired_ledger(&relay);
	assert_eq!(
		later(&mut ledger, &relay, LookupAnswer::Outdated),
		[
			Effect::GrindrToken(TokenChange::DeleteOrphans),
			Effect::OutdatedNotice
		]
	);
	assert_eq!(ledger.view(), HelperView::Outdated);
	assert!(!relay.paired());
	assert_eq!(relay.orphaned_records(), Default::default());
	assert_eq!(relay.take_stop().unwrap(), Some(Stop::Outdated));
	assert_eq!(
		ledger.lookup_due(&relay, NOW + 10 * LOOKUP_INTERVAL_SECONDS),
		None
	);
	assert_eq!(
		ledger.receive(
			&answer(&helper, 2, paired(Some(FCM_TOKEN))),
			&relay,
			PROFILE,
			NOW
		),
		Err(PairingError::UnexpectedAnswer)
	);
	let stored = ledger.to_stored();
	assert_eq!(HelperLedger::from_stored(&stored), Ok(ledger.clone()));
	let effects = ledger.turn_off(&relay).unwrap();
	assert!(!effects
		.iter()
		.any(|effect| matches!(effect, Effect::Unenroll(_))));
}

#[test]
fn turning_on_after_an_unapproved_image_pairs_anew() {
	let relay = relay_ledger();
	let (mut ledger, helper) = paired_ledger(&relay);
	later(&mut ledger, &relay, LookupAnswer::Outdated);
	let effects = ledger
		.turn_on(HelperServer::Official, None, &relay)
		.unwrap();
	let Some(Effect::Open(pair)) = effects.last() else {
		panic!("no pair link in {effects:?}");
	};
	assert_ne!(helper_side(pair).0, helper.0);
	assert_eq!(ledger.view(), HelperView::Pairing);
}

#[test]
fn a_broken_answer_stops_fast_mode_with_the_notice() {
	let relay = relay_ledger();
	let (mut ledger, helper) = paired_ledger(&relay);
	assert_eq!(
		ledger.receive(&answer(&helper, 2, broken()), &relay, PROFILE, NOW),
		Ok(vec![
			Effect::GrindrToken(TokenChange::DeleteOrphans),
			Effect::StoppedNotice
		])
	);
	assert_eq!(ledger.view(), HelperView::Stopped);
	assert!(!relay.paired());
	assert_eq!(relay.orphaned_records(), Default::default());
	assert_eq!(relay.take_stop().unwrap(), Some(Stop::Unverified));
}

#[test]
fn a_refused_answer_asks_to_pair_again() {
	let relay = relay_ledger();
	let (mut ledger, helper) = paired_ledger(&relay);
	assert_eq!(
		ledger.receive(
			&answer(&helper, 2, AnswerMessage::Refused),
			&relay,
			PROFILE,
			NOW
		),
		Ok(vec![])
	);
	assert_eq!(ledger.view(), HelperView::PairAgain);
}

#[test]
fn an_unpaired_answer_turns_fast_mode_off_and_forgets_the_pairing() {
	let relay = relay_ledger();
	let (mut ledger, helper) = paired_ledger(&relay);
	assert_eq!(
		ledger.receive(
			&answer(&helper, 2, AnswerMessage::Unpaired),
			&relay,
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
		ledger.lookup_due(&relay, NOW + LOOKUP_INTERVAL_SECONDS),
		None
	);
}

#[test]
fn turning_off_deletes_the_token_unenrolls_and_then_tells_the_helper() {
	let relay = relay_ledger();
	let (mut ledger, helper) = paired_ledger(&relay);
	let effects = ledger.turn_off(&relay).unwrap();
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
	let relay = relay_ledger();
	let (mut ledger, helper) = paired_ledger(&relay);
	ledger
		.receive(&answer(&helper, 2, broken()), &relay, PROFILE, NOW)
		.unwrap();
	let effects = ledger.turn_off(&relay).unwrap();
	assert!(!effects
		.iter()
		.any(|effect| matches!(effect, Effect::Unenroll(_))));
	let Some(Effect::Open(forget)) = effects.last() else {
		panic!("no forget link in {effects:?}");
	};
	assert_eq!(forget.route(), Route::Forget);
}

#[test]
fn pairing_again_deletes_the_old_token_before_the_new_pair_link() {
	let relay = relay_ledger();
	let (mut ledger, helper) = paired_ledger(&relay);
	ledger
		.receive(
			&answer(&helper, 2, AnswerMessage::Refused),
			&relay,
			PROFILE,
			NOW,
		)
		.unwrap();
	let effects = ledger
		.turn_on(HelperServer::Official, None, &relay)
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
	let relay = relay_ledger();
	let (mut first, _) = turned_on(&relay);
	first.cancel();
	assert_eq!(first, HelperLedger::new());
	let (mut ledger, _) = paired_ledger(&relay);
	ledger
		.turn_on(HelperServer::Official, None, &relay)
		.unwrap();
	assert_eq!(ledger.view(), HelperView::Pairing);
	ledger.cancel();
	assert_eq!(ledger.view(), HelperView::Paired);
	assert!(relay.paired());
}

#[test]
fn a_lookup_token_that_changed_goes_to_the_registrar() {
	let relay = relay_ledger();
	let (mut ledger, _) = paired_ledger(&relay);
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
			&relay,
			PROFILE,
			now
		),
		Ok(vec![])
	);
}

#[test]
fn the_ledger_comes_back_from_storage_as_it_was() {
	let relay = relay_ledger();
	let (pairing, helper) = turned_on(&relay);
	let mut waiting = pairing.clone();
	waiting
		.receive(&answer(&helper, 1, paired(None)), &relay, PROFILE, NOW)
		.unwrap();
	let mut renewing = waiting.clone();
	later(&mut renewing, &relay, LookupAnswer::Gone);
	let mut stopped = renewing.clone();
	stopped
		.receive(&answer(&helper, 2, broken()), &relay, PROFILE, NOW)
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
	let relay = relay_ledger();
	let (ledger, _) = paired_ledger(&relay);
	let stored = String::from_utf8(ledger.to_stored().to_vec()).unwrap();
	for damaged in [
		String::new(),
		"[]".to_owned(),
		stored.replace("\"v\":1", "\"v\":2"),
		stored.replace("\"ready\"", "\"pairing\""),
		stored.replace("\"received\":1", "\"received\":-1"),
		stored.replace("\"official\"", "\"elsewhere\""),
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
