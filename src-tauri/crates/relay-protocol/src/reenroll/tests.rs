use std::cell::Cell;
use std::collections::BTreeMap;

use super::*;
use crate::test_support::{Pairing, PairingBench, NOW};

fn fixed(fraction: f64) -> ReenrollPlan<impl Fn() -> f64> {
	ReenrollPlan::new(move || fraction)
}

fn seeded(seed: u64) -> ReenrollPlan<impl Fn() -> f64> {
	let state = Cell::new(seed);
	ReenrollPlan::new(move || {
		let next = state
			.get()
			.wrapping_mul(6_364_136_223_846_793_005)
			.wrapping_add(1_442_695_040_888_963_407);
		state.set(next);
		(next >> 11) as f64 / (1u64 << 53) as f64
	})
}

fn run(tries: i64) -> ReenrollRun {
	ReenrollRun {
		number: 1,
		since: NOW,
		tries,
	}
}

fn retry(tries: i64, asked_ms: Option<i64>) -> Retrying {
	Retrying {
		run: run(tries),
		asked_ms,
		now_seconds: NOW,
	}
}

#[test]
fn the_first_try_waits_a_minute_and_then_up_to_four_more() {
	assert_eq!(fixed(0.0).first_try_delay_ms(), FIRST_TRY_MS);
	assert_eq!(
		fixed(0.5).first_try_delay_ms(),
		FIRST_TRY_MS + FIRST_TRY_SPREAD_MS / 2
	);
	assert!(
		fixed(0.999_999).first_try_delay_ms()
			< FIRST_TRY_MS + FIRST_TRY_SPREAD_MS
	);
}

#[test]
fn ten_thousand_phones_woken_at_once_spread_their_first_tries_over_the_window()
{
	let plan = seeded(20_261_124);
	let mut per_second: BTreeMap<i64, usize> = BTreeMap::new();
	for _ in 0..10_000 {
		*per_second
			.entry(plan.first_try_delay_ms() / 1_000)
			.or_default() += 1;
	}
	let seconds = (FIRST_TRY_SPREAD_MS / 1_000) as usize;
	let even = 10_000 / seconds;
	assert!(*per_second.keys().next().unwrap() >= FIRST_TRY_MS / 1_000);
	assert!(per_second.len() >= seconds * 99 / 100);
	assert!(*per_second.values().max().unwrap() <= even * 2 + 1);
}

#[test]
fn each_wait_doubles_up_to_a_half_hour_and_varies_by_half_either_way() {
	for tries in 0..=20 {
		let full = FIRST_BACKOFF_MS << tries.min(BACKOFF_DOUBLINGS);
		assert_eq!(
			fixed(0.0).retry_delay_ms(retry(tries, None)),
			Some(full / 2)
		);
		assert_eq!(fixed(0.5).retry_delay_ms(retry(tries, None)), Some(full));
		assert!(
			fixed(0.999_999).retry_delay_ms(retry(tries, None)).unwrap()
				< full + full / 2
		);
	}
	assert_eq!(FIRST_BACKOFF_MS << BACKOFF_DOUBLINGS, 32 * 60_000);
}

#[test]
fn a_try_never_comes_sooner_than_the_server_asked() {
	for fraction in [0.0, 0.3, 0.999_999] {
		for asked_ms in [30_000, 600_000] {
			for tries in 0..=8 {
				let delay = fixed(fraction)
					.retry_delay_ms(retry(tries, Some(asked_ms)))
					.unwrap();
				assert!(delay >= asked_ms, "{fraction} {asked_ms} {tries}");
			}
		}
	}
	assert_eq!(
		fixed(0.0).retry_delay_ms(retry(0, Some(600_000))),
		Some(600_000)
	);
	assert_eq!(
		fixed(0.5).retry_delay_ms(retry(9, Some(600_000))),
		Some(32 * 60_000)
	);
}

#[test]
fn tries_stop_about_four_hours_after_the_wake() {
	let bench = PairingBench::new();
	bench.pair(Pairing::default());
	bench.ledger.begin_reenroll().unwrap();
	let plan = seeded(7);
	let began = NOW;
	bench.advance(plan.first_try_delay_ms() / 1_000);
	let mut tries = 1;
	loop {
		let run = bench.ledger.reenroll_run().unwrap();
		let now_seconds = bench.ledger.now();
		let Some(delay) = plan.retry_delay_ms(Retrying {
			run,
			asked_ms: None,
			now_seconds,
		}) else {
			break;
		};
		bench.ledger.reenroll_tried(&run).unwrap();
		bench.advance(delay / 1_000);
		tries += 1;
		assert!(bench.ledger.now() <= began + REENROLL_WINDOW_SECONDS);
	}
	assert!((8..=25).contains(&tries), "{tries} tries");
	assert!(bench.ledger.now() - began >= REENROLL_WINDOW_SECONDS - 50 * 60);
}

#[test]
fn a_run_is_active_for_its_window_only() {
	let bench = PairingBench::new();
	assert_eq!(bench.ledger.active_reenroll(), None);
	bench.pair(Pairing::default());
	bench.ledger.begin_reenroll().unwrap();
	assert!(bench.ledger.active_reenroll().is_some());
	bench.advance(REENROLL_WINDOW_SECONDS);
	assert!(bench.ledger.active_reenroll().is_some());
	bench.advance(1);
	assert_eq!(bench.ledger.active_reenroll(), None);
	let run = bench.ledger.reenroll_run().unwrap();
	assert_eq!(
		fixed(0.0).retry_delay_ms(Retrying {
			run,
			asked_ms: None,
			now_seconds: bench.ledger.now(),
		}),
		None
	);
}

#[test]
fn a_run_belongs_to_its_pairing_and_only_its_own_end_ends_it() {
	let bench = PairingBench::new();
	let ledger = &bench.ledger;
	ledger.begin_reenroll().unwrap();
	assert_eq!(ledger.reenroll_run(), None);
	bench.pair(Pairing::default());
	ledger.begin_reenroll().unwrap();
	let first = ledger.reenroll_run().unwrap();
	ledger.reenroll_tried(&first).unwrap();
	assert_eq!(ledger.reenroll_run().map(|run| run.tries), Some(1));
	ledger.begin_reenroll().unwrap();
	let second = ledger.reenroll_run().unwrap();
	assert_eq!(second.tries, 0);
	ledger.reenroll_tried(&first).unwrap();
	assert_eq!(ledger.reenroll_run().map(|run| run.tries), Some(0));
	assert!(!ledger.end_reenroll(&first).unwrap());
	assert_eq!(ledger.reenroll_run(), Some(second));
	assert!(ledger.end_reenroll(&second).unwrap());
	assert_eq!(ledger.reenroll_run(), None);
	ledger.begin_reenroll().unwrap();
	assert!(ledger.reenroll_run().unwrap().number > second.number);
	bench.pair(Pairing {
		instance: "relay-b",
		..Pairing::default()
	});
	assert_eq!(ledger.reenroll_run(), None);
	ledger.begin_reenroll().unwrap();
	ledger.forget(None).unwrap();
	assert_eq!(ledger.reenroll_run(), None);
}

#[test]
fn a_first_try_is_pending_only_before_any_try_within_five_minutes() {
	assert!(first_try_pending(&run(0), NOW));
	assert!(first_try_pending(&run(0), NOW + 299));
	assert!(!first_try_pending(&run(0), NOW + 300));
	assert!(!first_try_pending(&run(0), NOW - 1));
	assert!(!first_try_pending(&run(1), NOW + 10));
}
