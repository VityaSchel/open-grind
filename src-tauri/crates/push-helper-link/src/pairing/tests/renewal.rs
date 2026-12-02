use serde_json::Value;

use super::*;

pub(super) const MINUTE: i64 = 60;
pub(super) const HOUR: i64 = 60 * MINUTE;
pub(super) const DAY: i64 = 24 * HOUR;
pub(super) const WAITS: [i64; 5] =
	[15 * MINUTE, 30 * MINUTE, HOUR, 2 * HOUR, 4 * HOUR];

pub(super) fn gone_at(pairing: &mut HelperPairing, now: i64) -> ForegroundStep {
	pairing.foreground(Lookup::Gone, now).unwrap()
}

pub(super) fn tried_at(pairing: &mut HelperPairing, now: i64) {
	let step = gone_at(pairing, now);
	assert!(matches!(step, ForegroundStep::Open(_)), "{step:?}");
}

pub(super) fn waits_at(pairing: &mut HelperPairing, now: i64) {
	let before = pairing.clone();
	assert_eq!(gone_at(pairing, now), ForegroundStep::Nothing);
	assert_eq!(pairing, &before);
}

pub(super) fn asks_to_pair_again_at(pairing: &mut HelperPairing, now: i64) {
	assert_eq!(gone_at(pairing, now), ForegroundStep::ShowPairAgain);
	assert_eq!(
		pairing.status(),
		&PairingStatus::PairAgain(PairAgainReason::Unanswered)
	);
}

pub(super) fn renewal(pairing: &HelperPairing) -> Renewal {
	match pairing.status() {
		PairingStatus::Renewing(renewal) => *renewal,
		status => panic!("not renewing: {status:?}"),
	}
}

pub(super) fn renewing(renewal: Renewal) -> HelperPairing {
	let mut pairing = paired_pairing(HelperServer::Official);
	pairing.status = PairingStatus::Renewing(renewal);
	pairing
}

pub(super) fn unanswered(renewals: u8, since: i64) -> Renewal {
	Renewal {
		tries: renewals,
		next_try: 0,
		unanswered: Some(Unanswered { renewals, since }),
	}
}

fn next_waits(pairing: &mut HelperPairing, mut now: i64) -> Vec<i64> {
	WAITS
		.iter()
		.chain(&[4 * HOUR])
		.map(|_| {
			tried_at(pairing, now);
			let wait = renewal(pairing).next_try - now;
			waits_at(pairing, now + wait - 1);
			now += wait;
			wait
		})
		.collect()
}

#[test]
fn renewals_without_an_answer_are_tried_ever_less_often_up_to_every_four_hours()
{
	let mut pairing = paired_pairing(HelperServer::Official);
	assert_eq!(
		next_waits(&mut pairing, NOW),
		[&WAITS[..], &[4 * HOUR]].concat()
	);
	assert_eq!(renewal(&pairing).tries, 6);
}

#[test]
fn a_renewal_that_is_not_due_yet_changes_nothing_and_opens_nothing() {
	let mut pairing = paired_pairing(HelperServer::Official);
	tried_at(&mut pairing, NOW);
	let sent = pairing.current.as_ref().unwrap().sent.last();
	waits_at(&mut pairing, NOW);
	waits_at(&mut pairing, NOW + FIRST_WAIT - 1);
	assert_eq!(pairing.current.as_ref().unwrap().sent.last(), sent);
	tried_at(&mut pairing, NOW + FIRST_WAIT);
	assert_eq!(pairing.current.as_ref().unwrap().sent.last(), sent + 1);
}

#[test]
fn a_settled_state_starts_the_spacing_over() {
	for settles in ["paired", "ready", "registering"] {
		let mut pairing = paired_pairing(HelperServer::Official);
		let channel = current(&pairing);
		next_waits(&mut pairing, NOW);
		match settles {
			"paired" => {
				receive(
					&mut pairing,
					&from_helper(&channel, 2, paired(EnrollmentState::Ready)),
				)
				.unwrap();
			}
			"ready" => {
				pairing
					.foreground(Lookup::Enrolled(EnrollmentState::Ready), NOW)
					.unwrap();
			}
			_ => {
				pairing
					.foreground(
						Lookup::Enrolled(EnrollmentState::Registering),
						NOW,
					)
					.unwrap();
			}
		}
		assert_eq!(
			next_waits(&mut pairing, NOW)[..],
			[&WAITS[..], &[4 * HOUR]].concat(),
			"{settles}"
		);
	}
}

#[test]
fn a_settled_state_starts_the_series_without_an_answer_over() {
	let mut pairing = renewing(unanswered(2, NOW - 2 * DAY));
	pairing
		.foreground(Lookup::Enrolled(EnrollmentState::Ready), NOW)
		.unwrap();
	tried_at(&mut pairing, NOW);
	assert_eq!(pairing.status(), &first_try());
}

#[test]
fn pair_again_waits_for_a_day_without_an_answer() {
	for (renewals, elapsed, gives_up) in [
		(1, 23 * HOUR, false),
		(2, 23 * HOUR, false),
		(1, DAY, false),
		(1, 30 * DAY, false),
		(2, DAY - 1, false),
		(2, DAY, true),
		(2, 30 * DAY, true),
		(u8::MAX, DAY - 1, false),
		(u8::MAX, DAY, true),
	] {
		let mut pairing = renewing(unanswered(renewals, NOW - elapsed));
		if gives_up {
			asks_to_pair_again_at(&mut pairing, NOW);
			waits_at(&mut pairing, NOW + DAY);
		} else {
			tried_at(&mut pairing, NOW);
			assert_eq!(
				renewal(&pairing).unanswered,
				Some(Unanswered {
					renewals: renewals.saturating_add(1),
					since: NOW - elapsed,
				}),
				"{renewals} {elapsed}"
			);
		}
	}
}

#[test]
fn one_app_open_after_a_long_break_is_not_enough_for_pair_again() {
	let mut pairing = paired_pairing(HelperServer::Official);
	tried_at(&mut pairing, NOW);
	tried_at(&mut pairing, NOW + 3 * DAY);
	waits_at(&mut pairing, NOW + 3 * DAY + 30 * MINUTE - 1);
	asks_to_pair_again_at(&mut pairing, NOW + 3 * DAY + 30 * MINUTE);
}

#[test]
fn a_renewal_that_is_not_due_yet_never_asks_to_pair_again() {
	let mut pairing = renewing(Renewal {
		next_try: NOW + MINUTE,
		..unanswered(9, NOW - 2 * DAY)
	});
	waits_at(&mut pairing, NOW);
	asks_to_pair_again_at(&mut pairing, NOW + MINUTE);
}

#[test]
fn a_renewal_answered_after_pair_again_was_shown_still_ends_it() {
	let mut pairing = renewing(unanswered(2, NOW - DAY));
	let channel = current(&pairing);
	asks_to_pair_again_at(&mut pairing, NOW);
	receive(
		&mut pairing,
		&from_helper(&channel, 2, paired(EnrollmentState::Ready)),
	)
	.unwrap();
	assert_eq!(pairing.status(), &PairingStatus::Ready);
}

#[test]
fn a_series_start_in_the_future_is_treated_as_now() {
	for ahead in [1, DAY, 400 * DAY, i64::MAX - NOW] {
		let mut pairing = renewing(unanswered(5, NOW + ahead));
		tried_at(&mut pairing, NOW);
		assert_eq!(
			renewal(&pairing).unanswered,
			Some(Unanswered {
				renewals: 6,
				since: NOW
			}),
			"{ahead}"
		);
	}
}

#[test]
fn a_clock_set_back_by_a_day_delays_the_next_try_by_four_hours_at_most() {
	let mut pairing = paired_pairing(HelperServer::Official);
	tried_at(&mut pairing, NOW + DAY);
	tried_at(&mut pairing, NOW);
	assert_eq!(renewal(&pairing).next_try, NOW + 30 * MINUTE);
	for (ahead, due) in [
		(-1, true),
		(0, true),
		(1, false),
		(4 * HOUR, false),
		(4 * HOUR + 1, true),
		(400 * DAY, true),
		(i64::MAX - NOW, true),
	] {
		let mut pairing = renewing(Renewal {
			next_try: NOW + ahead,
			..unanswered(1, NOW)
		});
		if due {
			tried_at(&mut pairing, NOW);
		} else {
			waits_at(&mut pairing, NOW);
		}
	}
}

#[test]
fn a_clock_set_forward_makes_a_try_due_and_counts_toward_the_day() {
	let mut pairing = paired_pairing(HelperServer::Official);
	tried_at(&mut pairing, NOW);
	tried_at(&mut pairing, NOW + FIRST_WAIT);
	asks_to_pair_again_at(&mut pairing, NOW + 400 * DAY);
}

#[test]
fn the_farthest_clock_and_the_most_tries_do_not_overflow() {
	let mut pairing = renewing(Renewal {
		tries: u8::MAX,
		next_try: i64::MIN,
		unanswered: Some(Unanswered {
			renewals: 1,
			since: i64::MIN,
		}),
	});
	tried_at(&mut pairing, i64::MAX);
	assert_eq!(
		renewal(&pairing),
		Renewal {
			tries: u8::MAX,
			next_try: i64::MAX,
			unanswered: Some(Unanswered {
				renewals: 2,
				since: i64::MIN,
			}),
		}
	);
}

#[test]
fn stopping_ends_the_renewal() {
	for stopped in [PairingStatus::Broken(broken()), PairingStatus::Outdated] {
		let mut pairing = renewing(unanswered(1, NOW));
		if stopped == PairingStatus::Outdated {
			pairing.stop_outdated();
		} else {
			pairing.stop(broken());
		}
		assert_eq!(pairing.status(), &stopped);
		waits_at(&mut pairing, NOW + 2 * DAY);
		assert!(pairing.stored().get("renewal").is_none());
	}
}

fn stored_again(pairing: &HelperPairing) -> HelperPairing {
	HelperPairing::from_stored(&pairing.stored()).unwrap()
}

#[test]
fn a_renewal_comes_back_from_storage_as_it_was() {
	for kept in [
		Renewal::UNTRIED,
		unanswered(1, NOW),
		unanswered(u8::MAX, i64::MAX),
		Renewal {
			tries: 7,
			next_try: NOW + HOUR,
			unanswered: None,
		},
		Renewal {
			tries: 9,
			next_try: i64::MIN,
			unanswered: Some(Unanswered {
				renewals: 2,
				since: NOW,
			}),
		},
	] {
		let pairing = renewing(kept);
		assert_eq!(stored_again(&pairing), pairing);
	}
}

fn stored_by_an_earlier_build(unanswered: u8) -> Value {
	let mut stored = paired_pairing(HelperServer::Official).stored();
	stored["status"] = json!({ "renewing": unanswered });
	stored
}

#[test]
fn a_renewal_stored_by_an_earlier_build_reads_as_a_series_that_begins_now() {
	for before in [0, 1, u8::MAX] {
		let mut pairing =
			HelperPairing::from_stored(&stored_by_an_earlier_build(before))
				.unwrap();
		tried_at(&mut pairing, NOW);
		assert_eq!(pairing.status(), &first_try(), "{before}");
	}
}

#[test]
fn an_earlier_build_still_reads_the_status_of_a_renewal() {
	for (kept, renewals) in [
		(Renewal::UNTRIED, 0),
		(unanswered(1, NOW), 1),
		(unanswered(u8::MAX, NOW), u8::MAX),
	] {
		let stored = renewing(kept).stored();
		assert_eq!(stored["status"], json!({ "renewing": renewals }));
		let expected: Vec<&String> =
			stored.as_object().unwrap().keys().collect();
		assert_eq!(expected, ["current", "renewal", "status"]);
	}
}

fn reads_as_untried(stored: &Value) {
	assert_eq!(
		HelperPairing::from_stored(stored)
			.map(|pairing| pairing.status().clone()),
		Ok(PairingStatus::Renewing(Renewal::UNTRIED)),
		"{stored}"
	);
}

#[test]
fn a_damaged_stored_renewal_reads_as_untried() {
	let stored = renewing(unanswered(2, NOW)).stored();
	assert_ne!(
		HelperPairing::from_stored(&stored)
			.map(|pairing| pairing.status().clone()),
		Ok(PairingStatus::Renewing(Renewal::UNTRIED))
	);
	for (name, value) in [
		("tries", json!(-1)),
		("tries", json!(256)),
		("tries", json!("1")),
		("nextTry", json!(1.5)),
		("nextTry", Value::Null),
		("since", Value::Null),
		("since", json!("now")),
	] {
		let mut damaged = stored.clone();
		damaged["renewal"][name] = value;
		reads_as_untried(&damaged);
	}
	for name in ["tries", "nextTry", "since"] {
		let mut damaged = stored.clone();
		damaged["renewal"].as_object_mut().unwrap().remove(name);
		reads_as_untried(&damaged);
	}
	for renewal in [json!([]), json!({}), json!("soon"), Value::Null] {
		let mut damaged = stored.clone();
		damaged["renewal"] = renewal;
		reads_as_untried(&damaged);
	}
	let mut without_renewals = stored.clone();
	without_renewals["status"] = json!({ "renewing": 0 });
	reads_as_untried(&without_renewals);
	let mut without_a_start = renewing(Renewal {
		unanswered: None,
		..unanswered(2, NOW)
	})
	.stored();
	without_a_start["status"] = json!({ "renewing": 2 });
	reads_as_untried(&without_a_start);
}

#[test]
fn a_malformed_status_is_refused_whatever_renewal_is_stored_beside_it() {
	let stored = renewing(unanswered(2, NOW)).stored();
	for status in [
		json!({ "renewing": 256 }),
		json!({ "renewing": -1 }),
		json!({ "renewing": 1.5 }),
		json!({ "renewing": "2" }),
		json!({ "renewing": Value::Null }),
		json!({ "renewing": 2, "pairAgain": "refused" }),
		json!("renewing"),
		Value::Null,
	] {
		for renewal in [stored["renewal"].clone(), json!([])] {
			let mut damaged = stored.clone();
			damaged["status"] = status.clone();
			damaged["renewal"] = renewal;
			assert_eq!(
				HelperPairing::from_stored(&damaged),
				Err(PairingError::Stored),
				"{damaged}"
			);
		}
	}
	let mut damaged = stored;
	damaged.as_object_mut().unwrap().remove("status");
	assert_eq!(
		HelperPairing::from_stored(&damaged),
		Err(PairingError::Stored)
	);
}

#[test]
fn a_damaged_stored_renewal_keeps_the_pairing() {
	let pairing = renewing(unanswered(2, NOW));
	let mut damaged = pairing.stored();
	damaged["renewal"] = json!([]);
	let mut kept = HelperPairing::from_stored(&damaged).unwrap();
	assert_eq!(kept.current, pairing.current);
	tried_at(&mut kept, NOW);
	assert_eq!(kept.status(), &first_try());
}
