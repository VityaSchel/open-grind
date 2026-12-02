use super::{InboundCounter, OutboundCounter};
use crate::error::CounterError;

#[test]
fn an_outbound_counter_starts_at_one_and_only_moves_forward() {
	let mut counter = OutboundCounter::new();
	assert_eq!(counter.last(), 0);
	assert_eq!(counter.advance(), Ok(1));
	assert_eq!(counter.advance(), Ok(2));
	assert_eq!(counter.last(), 2);
}

#[test]
fn a_resumed_outbound_counter_continues_after_its_last_value() {
	let mut counter = OutboundCounter::resume(41).unwrap();
	assert_eq!(counter.advance(), Ok(42));
	assert_eq!(OutboundCounter::resume(-1), Err(CounterError::NotPositive));
}

#[test]
fn an_outbound_counter_at_its_end_refuses_to_wrap() {
	let mut counter = OutboundCounter::resume(i64::MAX).unwrap();
	assert_eq!(counter.advance(), Err(CounterError::Exhausted));
	assert_eq!(counter.last(), i64::MAX);
}

#[test]
fn an_inbound_counter_accepts_only_values_above_the_last_one() {
	let mut counter = InboundCounter::new();
	assert_eq!(counter.accept(1), Ok(()));
	assert_eq!(counter.accept(5), Ok(()));
	assert_eq!(counter.accept(5), Err(CounterError::Replayed));
	assert_eq!(counter.accept(4), Err(CounterError::Backwards));
	assert_eq!(counter.accept(6), Ok(()));
	assert_eq!(counter.last(), 6);
}

#[test]
fn an_inbound_counter_refuses_zero_and_negative_values() {
	let mut counter = InboundCounter::new();
	assert_eq!(counter.accept(0), Err(CounterError::NotPositive));
	assert_eq!(counter.accept(-3), Err(CounterError::NotPositive));
	assert_eq!(counter.last(), 0);
}

#[test]
fn a_refused_or_checked_value_leaves_the_inbound_counter_where_it_was() {
	let mut counter = InboundCounter::resume(9).unwrap();
	assert_eq!(counter.check(10), Ok(()));
	assert_eq!(counter.last(), 9);
	assert_eq!(counter.accept(3), Err(CounterError::Backwards));
	assert_eq!(counter.last(), 9);
	assert_eq!(InboundCounter::resume(-1), Err(CounterError::NotPositive));
}
