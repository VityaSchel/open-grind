use super::renewal::*;
use super::*;

fn later(retry_after_seconds: Option<i64>) -> AnswerMessage {
	AnswerMessage::Later {
		retry_after_seconds,
	}
}

fn answered_later(
	pairing: &mut HelperPairing,
	counter: i64,
	retry_after_seconds: Option<i64>,
	now: i64,
) -> Result<Received, PairingError> {
	let channel = current(pairing);
	pairing.receive(
		&from_helper(&channel, counter, later(retry_after_seconds)),
		&relay_ledger(),
		now,
	)
}

fn changes_only_the_counter(status: PairingStatus) {
	let mut pairing = paired_pairing(HelperServer::Official);
	pairing.status = status.clone();
	let mut expected = pairing.clone();
	expected
		.current
		.as_mut()
		.unwrap()
		.received
		.accept(2)
		.unwrap();
	assert_eq!(
		answered_later(&mut pairing, 2, Some(60), NOW),
		Ok(Received::Later)
	);
	assert_eq!(pairing, expected);
	assert_eq!(pairing.status(), &status);
}

fn is_refused_and_changes_nothing(status: PairingStatus) {
	let mut pairing = paired_pairing(HelperServer::Official);
	pairing.status = status;
	let before = pairing.clone();
	assert_eq!(
		answered_later(&mut pairing, 2, Some(60), NOW),
		Err(PairingError::UnexpectedAnswer)
	);
	assert_eq!(pairing, before);
}

#[test]
fn later_while_ready_changes_nothing() {
	changes_only_the_counter(PairingStatus::Ready);
}

#[test]
fn later_while_registering_changes_nothing() {
	changes_only_the_counter(PairingStatus::Registering);
}

#[test]
fn later_after_pair_again_was_asked_for_changes_nothing() {
	for reason in [
		PairAgainReason::Refused,
		PairAgainReason::Unanswered,
		PairAgainReason::Rejected,
	] {
		changes_only_the_counter(PairingStatus::PairAgain(reason));
	}
}

#[test]
fn later_while_broken_leaves_it_stopped() {
	is_refused_and_changes_nothing(PairingStatus::Broken(broken()));
}

#[test]
fn later_while_outdated_leaves_it_stopped() {
	is_refused_and_changes_nothing(PairingStatus::Outdated);
}

#[test]
fn later_once_unpaired_opens_under_no_key() {
	let mut pairing = paired_pairing(HelperServer::Official);
	let channel = current(&pairing);
	receive(
		&mut pairing,
		&from_helper(&channel, 2, AnswerMessage::Unpaired),
	)
	.unwrap();
	let before = pairing.clone();
	assert_eq!(
		receive(&mut pairing, &from_helper(&channel, 3, later(None))),
		Err(PairingError::Link(LinkError::CannotOpen))
	);
	assert_eq!(pairing, before);
}

#[test]
fn later_during_a_first_pairing_is_unexpected() {
	let mut pairing = started(HelperServer::Official);
	let channel = pending(&pairing);
	let before = pairing.clone();
	assert_eq!(
		receive(&mut pairing, &from_helper(&channel, 1, later(None))),
		Err(PairingError::UnexpectedAnswer)
	);
	assert_eq!(pairing, before);
}

#[test]
fn later_under_the_key_of_a_replacement_still_pending_is_unexpected() {
	let mut pairing = paired_pairing(HelperServer::Official);
	tried_at(&mut pairing, NOW);
	pairing.pair_again(HelperServer::Official, None).unwrap();
	let new = pending(&pairing);
	let before = pairing.clone();
	assert_eq!(
		receive(&mut pairing, &from_helper(&new, 1, later(None))),
		Err(PairingError::UnexpectedAnswer)
	);
	assert_eq!(pairing, before);
	assert_eq!(
		answered_later(&mut pairing, 2, None, NOW),
		Ok(Received::Later)
	);
	assert_eq!(renewal(&pairing).unanswered, None);
	assert!(pairing.awaits_pairing());
}

#[test]
fn later_while_renewing_keeps_the_tries_and_the_wait_and_clears_the_unanswered()
{
	let mut pairing = paired_pairing(HelperServer::Official);
	tried_at(&mut pairing, NOW);
	assert_eq!(
		answered_later(&mut pairing, 2, None, NOW + 10),
		Ok(Received::Later)
	);
	assert_eq!(
		renewal(&pairing),
		Renewal {
			tries: 1,
			next_try: NOW + FIRST_WAIT,
			unanswered: None,
		}
	);
	waits_at(&mut pairing, NOW + FIRST_WAIT - 1);
	tried_at(&mut pairing, NOW + FIRST_WAIT);
	assert_eq!(
		renewal(&pairing),
		Renewal {
			tries: 2,
			next_try: NOW + FIRST_WAIT + 30 * MINUTE,
			unanswered: Some(Unanswered {
				renewals: 1,
				since: NOW + FIRST_WAIT,
			}),
		}
	);
}

#[test]
fn the_next_try_waits_for_the_spacing_or_the_retry_delay_whichever_is_longer() {
	for (tries, retry_after, wait) in [
		(1, None, 15 * MINUTE),
		(1, Some(1), 15 * MINUTE),
		(1, Some(15 * MINUTE), 15 * MINUTE + 10),
		(1, Some(HOUR), HOUR + 10),
		(2, Some(20 * MINUTE), 30 * MINUTE),
		(2, Some(HOUR), HOUR + 10),
		(3, Some(HOUR), HOUR + 10),
		(4, Some(HOUR), 2 * HOUR),
		(5, Some(HOUR), 4 * HOUR),
	] {
		let mut pairing = renewing(Renewal {
			next_try: 0,
			..unanswered(tries - 1, NOW)
		});
		tried_at(&mut pairing, NOW);
		answered_later(&mut pairing, 2, retry_after, NOW + 10).unwrap();
		assert_eq!(
			renewal(&pairing).next_try,
			NOW + wait,
			"{tries} {retry_after:?}"
		);
		waits_at(&mut pairing, NOW + wait - 1);
		tried_at(&mut pairing, NOW + wait);
	}
}

#[test]
fn a_later_that_comes_once_the_next_try_is_due_only_waits_for_the_retry_delay()
{
	for (retry_after, wait) in [(None, 0), (Some(60), 60)] {
		let mut pairing = renewing(unanswered(1, NOW - HOUR));
		answered_later(&mut pairing, 2, retry_after, NOW).unwrap();
		assert_eq!(renewal(&pairing).next_try, NOW + wait);
		tried_at(&mut pairing, NOW + wait);
	}
}

#[test]
fn a_later_after_the_clock_was_set_back_only_waits_for_the_retry_delay() {
	for ahead in [4 * HOUR + 1, 400 * DAY, i64::MAX - NOW] {
		let mut pairing = renewing(Renewal {
			next_try: NOW + ahead,
			..unanswered(1, NOW)
		});
		answered_later(&mut pairing, 2, Some(60), NOW).unwrap();
		assert_eq!(renewal(&pairing).next_try, NOW + 60, "{ahead}");
	}
}

#[test]
fn ten_later_answers_in_a_row_end_at_four_hours_between_tries() {
	let mut pairing = paired_pairing(HelperServer::Official);
	let mut now = NOW;
	let mut waits = Vec::new();
	for counter in 2..12 {
		tried_at(&mut pairing, now);
		answered_later(&mut pairing, counter, None, now + 10).unwrap();
		let wait = renewal(&pairing).next_try - now;
		waits_at(&mut pairing, now + wait - 1);
		waits.push(wait);
		now += wait;
	}
	assert_eq!(waits[..5], WAITS);
	assert_eq!(waits[5..], [4 * HOUR; 5]);
	let channel = current(&pairing);
	receive(
		&mut pairing,
		&from_helper(&channel, 12, paired(EnrollmentState::Ready)),
	)
	.unwrap();
	tried_at(&mut pairing, now);
	assert_eq!(renewal(&pairing).next_try, now + FIRST_WAIT);
}

#[test]
fn a_later_between_unanswered_renewals_counts_none_of_them_toward_the_day() {
	let mut pairing = paired_pairing(HelperServer::Official);
	tried_at(&mut pairing, NOW);
	tried_at(&mut pairing, NOW + 15 * MINUTE);
	answered_later(&mut pairing, 2, None, NOW + 20 * MINUTE).unwrap();
	let since = NOW + DAY;
	tried_at(&mut pairing, since);
	assert_eq!(
		renewal(&pairing).unanswered,
		Some(Unanswered { renewals: 1, since })
	);
	tried_at(&mut pairing, since + HOUR);
	tried_at(&mut pairing, since + DAY - 1);
	asks_to_pair_again_at(&mut pairing, since + DAY + 4 * HOUR);
}

#[test]
fn one_unanswered_renewal_on_each_side_of_a_later_is_not_two() {
	let mut pairing = paired_pairing(HelperServer::Official);
	tried_at(&mut pairing, NOW);
	answered_later(&mut pairing, 2, None, NOW + 10).unwrap();
	let since = NOW + HOUR;
	tried_at(&mut pairing, since);
	tried_at(&mut pairing, since + 2 * DAY);
	waits_at(&mut pairing, since + 2 * DAY + HOUR - 1);
	asks_to_pair_again_at(&mut pairing, since + 2 * DAY + HOUR);
}

#[test]
fn a_week_of_later_answers_never_asks_to_pair_again() {
	for retry_after in [None, Some(1), Some(HOUR)] {
		let mut pairing = paired_pairing(HelperServer::Official);
		let mut counter = 1;
		let mut tries = 0;
		for check in 0..7 * 24 * 4 {
			let now = NOW + check * 15 * MINUTE;
			match gone_at(&mut pairing, now) {
				ForegroundStep::Open(_) => {
					tries += 1;
					counter += 1;
					answered_later(&mut pairing, counter, retry_after, now)
						.unwrap();
				}
				ForegroundStep::Nothing => {}
				ForegroundStep::ShowPairAgain => panic!("asked at {check}"),
			}
			assert!(matches!(pairing.status(), PairingStatus::Renewing(_)));
		}
		let in_the_first_four_hours = 4;
		let every_four_hours_after = 7 * 6;
		assert!(
			tries <= in_the_first_four_hours + every_four_hours_after,
			"{retry_after:?}: {tries}"
		);
		assert!(tries > every_four_hours_after, "{retry_after:?}: {tries}");
	}
}

#[test]
fn later_under_a_wrong_key_or_for_another_account_is_refused() {
	let mut pairing = paired_pairing(HelperServer::Official);
	tried_at(&mut pairing, NOW);
	let (key, account) = current(&pairing);
	let before = pairing.clone();
	let stranger = (PairingKey::generate().unwrap(), account);
	assert_eq!(
		receive(&mut pairing, &from_helper(&stranger, 2, later(None))),
		Err(PairingError::Link(LinkError::CannotOpen))
	);
	let another = (key, AccountTag::generate().unwrap());
	assert_eq!(
		receive(&mut pairing, &from_helper(&another, 2, later(None))),
		Err(PairingError::AccountMismatch)
	);
	assert_eq!(pairing, before);
}

#[test]
fn later_under_a_used_or_older_counter_is_refused() {
	let mut pairing = paired_pairing(HelperServer::Official);
	tried_at(&mut pairing, NOW);
	let before = pairing.clone();
	assert_eq!(
		answered_later(&mut pairing, 1, None, NOW),
		Err(PairingError::Counter(CounterError::Replayed))
	);
	assert_eq!(pairing, before);
	answered_later(&mut pairing, 5, None, NOW).unwrap();
	tried_at(&mut pairing, NOW + FIRST_WAIT);
	let before = pairing.clone();
	for (counter, refused) in [
		(5, CounterError::Replayed),
		(4, CounterError::Backwards),
		(0, CounterError::NotPositive),
	] {
		let answered = answered_later(&mut pairing, counter, None, NOW);
		let expected = match refused {
			CounterError::NotPositive => PairingError::Link(LinkError::Counter),
			_ => PairingError::Counter(refused),
		};
		assert_eq!(answered, Err(expected), "{counter}");
	}
	assert_eq!(pairing, before);
}

#[test]
fn a_refusal_after_later_still_asks_to_pair_again() {
	let mut pairing = paired_pairing(HelperServer::Official);
	let channel = current(&pairing);
	tried_at(&mut pairing, NOW);
	answered_later(&mut pairing, 2, None, NOW).unwrap();
	receive(
		&mut pairing,
		&from_helper(&channel, 3, AnswerMessage::Refused),
	)
	.unwrap();
	assert_eq!(
		pairing.status(),
		&PairingStatus::PairAgain(PairAgainReason::Refused)
	);
}

#[test]
fn a_renewal_put_off_comes_back_from_storage_as_it_was() {
	let mut pairing = paired_pairing(HelperServer::Official);
	tried_at(&mut pairing, NOW);
	answered_later(&mut pairing, 2, Some(HOUR), NOW).unwrap();
	assert_eq!(
		HelperPairing::from_stored(&pairing.stored()),
		Ok(pairing.clone())
	);
	waits_at(&mut pairing, NOW + HOUR - 1);
	tried_at(&mut pairing, NOW + HOUR);
}
