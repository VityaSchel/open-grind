use std::collections::BTreeSet;

use relay_protocol::{Credential, Enrollment, OrphanedTokens, RelayCommitment};
use serde_json::{json, Map, Value};

use super::{
	ForegroundStep, HelperPairing, Lookup, PairAgainReason, PairedOrigin,
	PairingStatus, Received, Renewal, Unanswered,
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
	answer_link, opened_request, relay_key, relay_ledger, small_template,
	APP_KEY, FCM_TOKEN, P256DH,
};

const NOW: i64 = 1_795_000_000;
const FIRST_WAIT: i64 = 15 * 60;

fn first_try() -> PairingStatus {
	PairingStatus::Renewing(Renewal {
		tries: 1,
		next_try: NOW + FIRST_WAIT,
		unanswered: Some(Unanswered {
			renewals: 1,
			since: NOW,
		}),
	})
}

fn receive(
	pairing: &mut HelperPairing,
	url: &str,
) -> Result<Received, PairingError> {
	pairing.receive(url, &relay_ledger(), NOW)
}

fn started(server: HelperServer) -> HelperPairing {
	HelperPairing::start(server, Some(&small_template()))
		.unwrap()
		.0
}

fn pending(pairing: &HelperPairing) -> (PairingKey, AccountTag) {
	let channel = pairing.pending.as_ref().unwrap();
	(channel.key.clone(), channel.account.clone())
}

fn current(pairing: &HelperPairing) -> (PairingKey, AccountTag) {
	let channel = pairing.current.as_ref().unwrap();
	(channel.key.clone(), channel.account.clone())
}

fn both_kinds() -> [HelperServer; 2] {
	[
		HelperServer::Official,
		HelperServer::Custom(crate::test_support::custom_server()),
	]
}

fn paired(state: EnrollmentState) -> AnswerMessage {
	AnswerMessage::Paired(Paired {
		state,
		enrollment: Enrollment {
			to: None,
			p256dh: P256DH.to_owned(),
			credential: Credential::AppKey(APP_KEY.to_owned()),
		},
		relay_key: relay_key(),
		fcm_token: match state {
			EnrollmentState::Ready => Some(FCM_TOKEN.to_owned()),
			EnrollmentState::Registering => None,
		},
	})
}

fn broken() -> Broken {
	Broken {
		cause: BrokenCause::Verification,
		code: "kms-key:user".to_owned(),
		ts: 1_795_000_000,
	}
}

fn from_helper(
	(key, account): &(PairingKey, AccountTag),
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

fn paired_pairing(server: HelperServer) -> HelperPairing {
	let mut pairing = started(server);
	let link =
		from_helper(&pending(&pairing), 1, paired(EnrollmentState::Ready));
	receive(&mut pairing, &link).unwrap();
	pairing
}

fn request(link: &SealedLink, key: &PairingKey) -> Map<String, Value> {
	opened_request(link, key)
}

fn renew_counter(step: ForegroundStep, key: &PairingKey) -> i64 {
	let ForegroundStep::Open(link) = step else {
		panic!("no renew link in {step:?}");
	};
	assert_eq!(link.route(), Route::Renew);
	request(&link, key)["n"].as_i64().unwrap()
}

#[test]
fn starting_sends_a_pair_link_under_a_new_key_and_account_numbered_one() {
	let (pairing, link) =
		HelperPairing::start(HelperServer::Official, Some(&small_template()))
			.unwrap();
	let (key, account) = pending(&pairing);
	assert_eq!(pairing.status(), &PairingStatus::Pairing);
	assert!(pairing.awaits_pairing());
	assert_eq!(pairing.account(), None);
	assert_eq!(link.route(), Route::Pair);
	assert_eq!(
		read_link(link.as_str()).unwrap().carried_key,
		Some(key.clone())
	);
	let pair = request(&link, &key);
	assert_eq!(pair["n"], json!(1));
	assert_eq!(pair["account"], json!(account.as_str()));
	assert_eq!(pair["server"], json!("official"));
	let other = started(HelperServer::Official);
	assert_ne!(pending(&other).0, key);
	assert_ne!(pending(&other).1, account);
}

#[test]
fn the_first_paired_answer_makes_the_pairing_current() {
	let mut pairing = started(HelperServer::Official);
	let channel = pending(&pairing);
	let received = receive(
		&mut pairing,
		&from_helper(&channel, 1, paired(EnrollmentState::Ready)),
	)
	.unwrap();
	let Received::Paired { paired, origin } = received else {
		panic!("not paired");
	};
	assert_eq!(origin, PairedOrigin::FirstPairing);
	assert_eq!(paired.enrollment.to, None);
	assert_eq!(
		paired.enrollment.credential,
		Credential::AppKey(APP_KEY.to_owned())
	);
	assert_eq!(paired.fcm_token.as_deref(), Some(FCM_TOKEN));
	assert_eq!(pairing.status(), &PairingStatus::Ready);
	assert!(!pairing.awaits_pairing());
	assert_eq!(pairing.account(), Some(&channel.1));
	assert_eq!(pairing.server(), Some(&HelperServer::Official));
}

#[test]
fn a_pairing_the_server_is_still_registering_waits_for_its_token() {
	let mut pairing = started(HelperServer::Official);
	let channel = pending(&pairing);
	receive(
		&mut pairing,
		&from_helper(&channel, 1, paired(EnrollmentState::Registering)),
	)
	.unwrap();
	assert_eq!(pairing.status(), &PairingStatus::Registering);
	assert_eq!(
		pairing.foreground(Lookup::Enrolled(EnrollmentState::Ready), NOW),
		Ok(ForegroundStep::Nothing)
	);
	assert_eq!(pairing.status(), &PairingStatus::Ready);
}

#[test]
fn a_replayed_or_older_answer_changes_nothing() {
	let mut pairing = started(HelperServer::Official);
	let channel = pending(&pairing);
	let first = from_helper(&channel, 1, paired(EnrollmentState::Ready));
	receive(&mut pairing, &first).unwrap();
	assert_eq!(
		receive(&mut pairing, &first),
		Err(PairingError::Counter(CounterError::Replayed))
	);
	assert_eq!(
		receive(
			&mut pairing,
			&from_helper(&channel, 1, AnswerMessage::Broken(broken()))
		),
		Err(PairingError::Counter(CounterError::Replayed))
	);
	assert_eq!(pairing.status(), &PairingStatus::Ready);
	receive(
		&mut pairing,
		&from_helper(&channel, 3, AnswerMessage::Refused),
	)
	.unwrap();
	assert_eq!(
		receive(
			&mut pairing,
			&from_helper(&channel, 2, AnswerMessage::Broken(broken()))
		),
		Err(PairingError::Counter(CounterError::Backwards))
	);
	assert_eq!(
		pairing.status(),
		&PairingStatus::PairAgain(PairAgainReason::Refused)
	);
}

#[test]
fn an_answer_for_another_account_is_refused_without_using_up_its_counter() {
	let mut pairing = started(HelperServer::Official);
	let (key, account) = pending(&pairing);
	let stranger = (key.clone(), AccountTag::generate().unwrap());
	assert_eq!(
		receive(
			&mut pairing,
			&from_helper(&stranger, 1, paired(EnrollmentState::Ready))
		),
		Err(PairingError::AccountMismatch)
	);
	assert_eq!(pairing.status(), &PairingStatus::Pairing);
	assert!(receive(
		&mut pairing,
		&from_helper(&(key, account), 1, paired(EnrollmentState::Ready))
	)
	.is_ok());
}

#[test]
fn an_answer_under_a_key_open_grind_does_not_hold_is_refused() {
	let mut pairing = paired_pairing(HelperServer::Official);
	let stranger = (
		PairingKey::generate().unwrap(),
		pairing.account().unwrap().clone(),
	);
	assert_eq!(
		receive(
			&mut pairing,
			&from_helper(&stranger, 5, AnswerMessage::Refused)
		),
		Err(PairingError::Link(LinkError::CannotOpen))
	);
	assert_eq!(
		receive(&mut pairing, "opengrind://push-helper?v=2&m=x"),
		Err(PairingError::Link(LinkError::Version))
	);
	assert_eq!(pairing.status(), &PairingStatus::Ready);
}

#[test]
fn a_lookup_that_finds_the_enrollment_asks_nothing_of_the_helper() {
	let mut pairing = paired_pairing(HelperServer::Official);
	for state in [EnrollmentState::Ready, EnrollmentState::Registering] {
		assert_eq!(
			pairing.foreground(Lookup::Enrolled(state), NOW),
			Ok(ForegroundStep::Nothing)
		);
	}
	assert_eq!(pairing.status(), &PairingStatus::Registering);
}

#[test]
fn a_lookup_that_answers_gone_sends_renew_under_the_current_key() {
	let mut pairing = paired_pairing(HelperServer::Official);
	let (key, account) = current(&pairing);
	let ForegroundStep::Open(link) =
		pairing.foreground(Lookup::Gone, NOW).unwrap()
	else {
		panic!("no renew link");
	};
	assert_eq!(link.route(), Route::Renew);
	assert_eq!(read_link(link.as_str()).unwrap().carried_key, None);
	let renew = request(&link, &key);
	assert_eq!(renew["n"], json!(2));
	assert_eq!(renew["account"], json!(account.as_str()));
	assert_eq!(pairing.status(), &first_try());
}

#[test]
fn a_renewal_answer_replaces_the_enrollment_and_ends_renewing() {
	let mut pairing = paired_pairing(HelperServer::Official);
	let channel = current(&pairing);
	pairing.foreground(Lookup::Gone, NOW).unwrap();
	let received = receive(
		&mut pairing,
		&from_helper(&channel, 2, paired(EnrollmentState::Registering)),
	)
	.unwrap();
	assert!(matches!(
		received,
		Received::Paired {
			origin: PairedOrigin::Renewal,
			..
		}
	));
	assert_eq!(pairing.status(), &PairingStatus::Registering);
	assert_eq!(
		renew_counter(
			pairing.foreground(Lookup::Gone, NOW).unwrap(),
			&channel.0
		),
		3
	);
	assert_eq!(pairing.status(), &first_try());
}

#[test]
fn a_lookup_that_finds_the_enrollment_again_ends_renewing() {
	let mut pairing = paired_pairing(HelperServer::Official);
	pairing.foreground(Lookup::Gone, NOW).unwrap();
	assert_eq!(
		pairing.foreground(Lookup::Enrolled(EnrollmentState::Ready), NOW),
		Ok(ForegroundStep::Nothing)
	);
	assert_eq!(pairing.status(), &PairingStatus::Ready);
	let step = pairing.foreground(Lookup::Gone, NOW).unwrap();
	assert!(matches!(step, ForegroundStep::Open(_)));
	assert_eq!(pairing.status(), &first_try());
}

#[test]
fn a_lookup_that_grindr_rejected_asks_the_user_to_pair_again_without_renewing()
{
	let mut pairing = paired_pairing(HelperServer::Official);
	assert_eq!(
		pairing.foreground(Lookup::Rejected, NOW),
		Ok(ForegroundStep::ShowPairAgain)
	);
	assert_eq!(
		pairing.status(),
		&PairingStatus::PairAgain(PairAgainReason::Rejected)
	);
	for lookup in [Lookup::Rejected, Lookup::Gone] {
		assert_eq!(
			pairing.foreground(lookup, NOW),
			Ok(ForegroundStep::Nothing)
		);
	}
	assert_eq!(
		started(HelperServer::Official).foreground(Lookup::Rejected, NOW),
		Ok(ForegroundStep::Nothing)
	);
}

#[test]
fn a_refused_renewal_asks_the_user_to_pair_again() {
	let mut pairing = paired_pairing(HelperServer::Official);
	let channel = current(&pairing);
	pairing.foreground(Lookup::Gone, NOW).unwrap();
	assert_eq!(
		receive(
			&mut pairing,
			&from_helper(&channel, 2, AnswerMessage::Refused)
		),
		Ok(Received::Refused)
	);
	assert_eq!(
		pairing.status(),
		&PairingStatus::PairAgain(PairAgainReason::Refused)
	);
	assert_eq!(
		pairing.foreground(Lookup::Gone, NOW),
		Ok(ForegroundStep::Nothing)
	);
	assert_eq!(
		pairing.foreground(Lookup::Enrolled(EnrollmentState::Ready), NOW),
		Ok(ForegroundStep::Nothing)
	);
	assert_eq!(pairing.status(), &PairingStatus::Ready);
}

#[test]
fn a_refusal_under_a_key_the_helper_has_not_taken_yet_is_unexpected() {
	let mut pairing = started(HelperServer::Official);
	let channel = pending(&pairing);
	assert_eq!(
		receive(
			&mut pairing,
			&from_helper(&channel, 1, AnswerMessage::Refused)
		),
		Err(PairingError::UnexpectedAnswer)
	);
	assert_eq!(pairing.status(), &PairingStatus::Pairing);
	assert!(receive(
		&mut pairing,
		&from_helper(&channel, 1, paired(EnrollmentState::Ready))
	)
	.is_ok());
}

#[test]
fn a_broken_answer_turns_fast_mode_off_until_the_user_turns_it_on_again() {
	for server in both_kinds() {
		let mut pairing = paired_pairing(server.clone());
		let channel = current(&pairing);
		pairing.pair_again(server.clone(), None).unwrap();
		assert_eq!(
			receive(
				&mut pairing,
				&from_helper(&channel, 2, AnswerMessage::Broken(broken()))
			),
			Ok(Received::Broken(broken())),
			"{server:?}"
		);
		assert_eq!(
			pairing.status(),
			&PairingStatus::Broken(broken()),
			"{server:?}"
		);
		assert!(!pairing.awaits_pairing(), "{server:?}");
		for lookup in [Lookup::Gone, Lookup::Enrolled(EnrollmentState::Ready)] {
			assert_eq!(
				pairing.foreground(lookup, NOW),
				Ok(ForegroundStep::Nothing),
				"{server:?}"
			);
		}
		assert_eq!(
			pairing.status(),
			&PairingStatus::Broken(broken()),
			"{server:?}"
		);
		for message in [paired(EnrollmentState::Ready), AnswerMessage::Refused]
		{
			assert_eq!(
				receive(&mut pairing, &from_helper(&channel, 3, message)),
				Err(PairingError::UnexpectedAnswer),
				"{server:?}"
			);
		}
		let again = Broken {
			cause: BrokenCause::Verification,
			code: "claim:debug-status".to_owned(),
			ts: 1_795_000_100,
		};
		assert_eq!(
			receive(
				&mut pairing,
				&from_helper(&channel, 3, AnswerMessage::Broken(again.clone()))
			),
			Ok(Received::Broken(again.clone())),
			"{server:?}"
		);
		assert_eq!(
			pairing.status(),
			&PairingStatus::Broken(again),
			"{server:?}"
		);
	}
}

#[test]
fn turning_fast_mode_on_again_after_a_broken_answer_pairs_anew() {
	for server in both_kinds() {
		let mut pairing = paired_pairing(server.clone());
		let old = current(&pairing);
		receive(
			&mut pairing,
			&from_helper(&old, 2, AnswerMessage::Broken(broken())),
		)
		.unwrap();
		let link = pairing.pair_again(server.clone(), None).unwrap();
		let new = pending(&pairing);
		assert_ne!(new.0, old.0, "{server:?}");
		assert_eq!(request(&link, &new.0)["n"], json!(1), "{server:?}");
		assert!(pairing.awaits_pairing(), "{server:?}");
		assert_eq!(
			pairing.status(),
			&PairingStatus::Broken(broken()),
			"{server:?}"
		);
		let received = receive(
			&mut pairing,
			&from_helper(&new, 1, paired(EnrollmentState::Ready)),
		)
		.unwrap();
		assert!(
			matches!(
				received,
				Received::Paired {
					origin: PairedOrigin::Replacement,
					..
				}
			),
			"{server:?}"
		);
		assert_eq!(pairing.status(), &PairingStatus::Ready, "{server:?}");
		assert_eq!(
			receive(
				&mut pairing,
				&from_helper(&old, 3, AnswerMessage::Refused)
			),
			Err(PairingError::Link(LinkError::CannotOpen)),
			"{server:?}"
		);
	}
}

#[test]
fn the_old_key_keeps_working_until_the_new_pairing_answers() {
	let mut pairing = paired_pairing(HelperServer::Official);
	let old = current(&pairing);
	pairing.foreground(Lookup::Gone, NOW).unwrap();
	pairing.pair_again(HelperServer::Official, None).unwrap();
	let new = pending(&pairing);
	let template = pairing.template(&small_template()).unwrap();
	assert_eq!(request(&template, &old.0)["n"], json!(3));
	assert_eq!(request(&template, &old.0)["account"], json!(old.1.as_str()));
	assert_eq!(
		receive(&mut pairing, &from_helper(&old, 2, AnswerMessage::Refused)),
		Ok(Received::Refused)
	);
	assert_eq!(pairing.account(), Some(&old.1));
	let received = receive(
		&mut pairing,
		&from_helper(&new, 1, paired(EnrollmentState::Ready)),
	)
	.unwrap();
	assert!(matches!(
		received,
		Received::Paired {
			origin: PairedOrigin::Replacement,
			..
		}
	));
	assert_eq!(pairing.account(), Some(&new.1));
	assert_eq!(pairing.status(), &PairingStatus::Ready);
	assert_eq!(
		renew_counter(pairing.foreground(Lookup::Gone, NOW).unwrap(), &new.0),
		2
	);
	assert_eq!(
		receive(&mut pairing, &from_helper(&old, 3, AnswerMessage::Refused)),
		Err(PairingError::Link(LinkError::CannotOpen))
	);
}

#[test]
fn a_broken_answer_under_the_new_key_means_the_helper_took_it_although_its_reply_was_lost(
) {
	for server in both_kinds() {
		let mut pairing = paired_pairing(server.clone());
		let old = current(&pairing);
		pairing.pair_again(server.clone(), None).unwrap();
		let new = pending(&pairing);
		assert_eq!(
			receive(
				&mut pairing,
				&from_helper(&new, 2, AnswerMessage::Broken(broken()))
			),
			Ok(Received::Broken(broken())),
			"{server:?}"
		);
		assert_eq!(pairing.account(), Some(&new.1), "{server:?}");
		assert_eq!(
			pairing.status(),
			&PairingStatus::Broken(broken()),
			"{server:?}"
		);
		assert_eq!(
			receive(
				&mut pairing,
				&from_helper(&old, 2, AnswerMessage::Broken(broken()))
			),
			Err(PairingError::Link(LinkError::CannotOpen)),
			"{server:?}"
		);
	}
}

#[test]
fn pairing_again_twice_keeps_only_the_newest_pending_key() {
	let mut pairing = paired_pairing(HelperServer::Official);
	pairing.pair_again(HelperServer::Official, None).unwrap();
	let replaced = pending(&pairing);
	pairing.pair_again(HelperServer::Official, None).unwrap();
	let newest = pending(&pairing);
	assert_ne!(replaced.0, newest.0);
	assert_eq!(
		receive(
			&mut pairing,
			&from_helper(&replaced, 1, paired(EnrollmentState::Ready))
		),
		Err(PairingError::Link(LinkError::CannotOpen))
	);
	assert!(receive(
		&mut pairing,
		&from_helper(&newest, 1, paired(EnrollmentState::Ready))
	)
	.is_ok());
}

#[test]
fn a_template_goes_to_the_current_pairing_only() {
	let mut pairing = started(HelperServer::Official);
	assert_eq!(
		pairing.template(&small_template()),
		Err(PairingError::NotPaired)
	);
	let channel = pending(&pairing);
	receive(
		&mut pairing,
		&from_helper(&channel, 1, paired(EnrollmentState::Ready)),
	)
	.unwrap();
	let link = pairing.template(&small_template()).unwrap();
	assert_eq!(link.route(), Route::Template);
	let sent = request(&link, &channel.0);
	assert_eq!(sent["n"], json!(2));
	assert_eq!(sent["account"], json!(channel.1.as_str()));
}

#[test]
fn turning_fast_mode_off_forgets_the_current_pairing() {
	let pairing = paired_pairing(HelperServer::Official);
	let channel = current(&pairing);
	let link = pairing.turn_off().unwrap().unwrap();
	assert_eq!(link.route(), Route::Forget);
	let forget = request(&link, &channel.0);
	assert_eq!(forget["n"], json!(2));
	assert_eq!(forget["accounts"], json!([channel.1.as_str()]));
	assert_eq!(started(HelperServer::Official).turn_off(), Ok(None));
}

#[test]
fn a_pairing_for_a_custom_server_remembers_it() {
	let server = HelperServer::Custom(crate::test_support::custom_server());
	let (mut pairing, link) =
		HelperPairing::start(server.clone(), None).unwrap();
	let channel = pending(&pairing);
	assert_eq!(
		request(&link, &channel.0)["server"]["url"],
		json!("https://relay.example.org")
	);
	receive(
		&mut pairing,
		&from_helper(&channel, 1, paired(EnrollmentState::Ready)),
	)
	.unwrap();
	assert_eq!(pairing.server(), Some(&server));
}

fn committed_relay() -> relay_protocol::Ledger<crate::test_support::MemoryStore>
{
	let relay = relay_ledger();
	relay
		.commit(&RelayCommitment {
			instance: "official".to_owned(),
			relay_key_hex: relay_key().hex(),
			profile_id: "1234".to_owned(),
			fcm_token: Some(FCM_TOKEN.to_owned()),
			to: None,
			p256dh: P256DH.to_owned(),
			credential: Credential::AppKey(APP_KEY.to_owned()),
			resync_ts: 1_795_000_000,
		})
		.unwrap();
	relay
}

#[test]
fn an_unpaired_answer_ends_the_pairing_and_forgets_its_relay_ledger() {
	let mut pairing = paired_pairing(HelperServer::Official);
	let channel = current(&pairing);
	let relay = committed_relay();
	assert!(relay.paired());
	assert_eq!(
		pairing.receive(
			&from_helper(&channel, 2, AnswerMessage::Unpaired),
			&relay,
			NOW
		),
		Ok(Received::Unpaired {
			orphaned_tokens: true
		})
	);
	assert_eq!(pairing.status(), &PairingStatus::Unpaired);
	assert_eq!(pairing.account(), None);
	assert!(!pairing.awaits_pairing());
	assert!(!relay.paired());
	assert_eq!(relay.enrollment(), None);
	assert_eq!(
		relay.orphans(),
		Some(OrphanedTokens {
			profile_id: "1234".to_owned(),
			tokens: BTreeSet::from([FCM_TOKEN.to_owned()]),
		})
	);
}

#[test]
fn nothing_is_left_to_use_once_the_helper_unpaired() {
	let mut pairing = paired_pairing(HelperServer::Official);
	let channel = current(&pairing);
	receive(
		&mut pairing,
		&from_helper(&channel, 2, AnswerMessage::Unpaired),
	)
	.unwrap();
	for lookup in [Lookup::Gone, Lookup::Enrolled(EnrollmentState::Ready)] {
		assert_eq!(
			pairing.foreground(lookup, NOW),
			Ok(ForegroundStep::Nothing)
		);
	}
	assert_eq!(
		pairing.template(&small_template()),
		Err(PairingError::NotPaired)
	);
	assert_eq!(
		receive(
			&mut pairing,
			&from_helper(&channel, 3, AnswerMessage::Refused)
		),
		Err(PairingError::Link(LinkError::CannotOpen))
	);
	assert_eq!(pairing.clone().turn_off(), Ok(None));
	pairing.pair_again(HelperServer::Official, None).unwrap();
	assert_eq!(pairing.status(), &PairingStatus::Pairing);
	let new = pending(&pairing);
	let received = receive(
		&mut pairing,
		&from_helper(&new, 1, paired(EnrollmentState::Ready)),
	)
	.unwrap();
	assert!(matches!(
		received,
		Received::Paired {
			origin: PairedOrigin::FirstPairing,
			..
		}
	));
}

#[test]
fn an_unpaired_answer_with_nothing_left_at_grindr_says_so() {
	let mut pairing = paired_pairing(HelperServer::Official);
	let channel = current(&pairing);
	assert_eq!(
		receive(
			&mut pairing,
			&from_helper(&channel, 2, AnswerMessage::Unpaired)
		),
		Ok(Received::Unpaired {
			orphaned_tokens: false
		})
	);
}

#[test]
fn unpairing_the_old_pairing_keeps_a_new_one_under_way() {
	let mut pairing = paired_pairing(HelperServer::Official);
	let old = current(&pairing);
	pairing.pair_again(HelperServer::Official, None).unwrap();
	let new = pending(&pairing);
	receive(&mut pairing, &from_helper(&old, 2, AnswerMessage::Unpaired))
		.unwrap();
	assert_eq!(pairing.status(), &PairingStatus::Pairing);
	assert!(pairing.awaits_pairing());
	let received = receive(
		&mut pairing,
		&from_helper(&new, 1, paired(EnrollmentState::Ready)),
	)
	.unwrap();
	assert!(matches!(
		received,
		Received::Paired {
			origin: PairedOrigin::FirstPairing,
			..
		}
	));
}

#[test]
fn an_unpaired_answer_under_the_new_key_ends_both_pairings() {
	let mut pairing = paired_pairing(HelperServer::Official);
	let old = current(&pairing);
	pairing.pair_again(HelperServer::Official, None).unwrap();
	let new = pending(&pairing);
	receive(&mut pairing, &from_helper(&new, 2, AnswerMessage::Unpaired))
		.unwrap();
	assert_eq!(pairing.status(), &PairingStatus::Unpaired);
	assert!(!pairing.awaits_pairing());
	assert_eq!(
		receive(&mut pairing, &from_helper(&old, 2, AnswerMessage::Refused)),
		Err(PairingError::Link(LinkError::CannotOpen))
	);
}

#[test]
fn a_broken_pairing_can_still_be_unpaired() {
	for server in both_kinds() {
		let mut pairing = paired_pairing(server.clone());
		let channel = current(&pairing);
		receive(
			&mut pairing,
			&from_helper(&channel, 2, AnswerMessage::Broken(broken())),
		)
		.unwrap();
		assert!(
			matches!(
				receive(
					&mut pairing,
					&from_helper(&channel, 3, AnswerMessage::Unpaired)
				),
				Ok(Received::Unpaired { .. })
			),
			"{server:?}"
		);
		assert_eq!(pairing.status(), &PairingStatus::Unpaired, "{server:?}");
	}
}

#[test]
fn a_stop_drops_a_pair_again_in_progress_so_its_answer_cannot_revive_the_pairing(
) {
	type Stopping = fn(&mut HelperPairing);
	let stops: [(HelperServer, PairingStatus, Stopping); 3] = [
		(
			HelperServer::Official,
			PairingStatus::Broken(broken()),
			|pairing| pairing.stop(broken()),
		),
		(
			HelperServer::Custom(crate::test_support::custom_server()),
			PairingStatus::Broken(broken()),
			|pairing| pairing.stop(broken()),
		),
		(HelperServer::Official, PairingStatus::Outdated, |pairing| {
			pairing.stop_outdated()
		}),
	];
	for (server, stopped, stop) in stops {
		let mut pairing = paired_pairing(server.clone());
		pairing.pair_again(server.clone(), None).unwrap();
		let new = pending(&pairing);
		stop(&mut pairing);
		assert!(!pairing.awaits_pairing(), "{server:?} {stopped:?}");
		assert_eq!(
			receive(
				&mut pairing,
				&from_helper(&new, 1, paired(EnrollmentState::Ready))
			),
			Err(PairingError::Link(LinkError::CannotOpen)),
			"{server:?} {stopped:?}"
		);
		assert_eq!(pairing.status(), &stopped, "{server:?} {stopped:?}");
	}
}

#[test]
fn an_unpaired_answer_before_the_first_pairing_answered_ends_it() {
	let mut pairing = started(HelperServer::Official);
	let channel = pending(&pairing);
	receive(
		&mut pairing,
		&from_helper(&channel, 1, AnswerMessage::Unpaired),
	)
	.unwrap();
	assert_eq!(pairing.status(), &PairingStatus::Unpaired);
	assert!(!pairing.awaits_pairing());
}

mod later;
mod renewal;
