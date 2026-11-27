pub struct Countdown<'a, C> {
	limit_ms: i64,
	started_ms: i64,
	now_ms: &'a C,
}

impl<'a, C: Fn() -> i64> Countdown<'a, C> {
	pub fn new(limit_ms: i64, now_ms: &'a C) -> Countdown<'a, C> {
		Countdown {
			limit_ms,
			started_ms: now_ms(),
			now_ms,
		}
	}

	pub fn left_ms(&self) -> i64 {
		let elapsed_ms = (self.now_ms)().saturating_sub(self.started_ms).max(0);
		self.limit_ms.max(0).saturating_sub(elapsed_ms).max(0)
	}
}

#[cfg(test)]
mod tests {
	use std::sync::atomic::{AtomicI64, Ordering};

	use super::Countdown;

	struct Clock(AtomicI64);

	impl Clock {
		fn at(ms: i64) -> Clock {
			Clock(AtomicI64::new(ms))
		}

		fn set(&self, ms: i64) {
			self.0.store(ms, Ordering::SeqCst);
		}

		fn advance(&self, ms: i64) {
			self.0.fetch_add(ms, Ordering::SeqCst);
		}

		fn now(&self) -> i64 {
			self.0.load(Ordering::SeqCst)
		}
	}

	#[test]
	fn the_time_left_falls_with_the_clock_and_stops_at_zero() {
		let clock = Clock::at(1_000);
		let now = || clock.now();
		let countdown = Countdown::new(5_000, &now);
		assert_eq!(countdown.left_ms(), 5_000);
		clock.advance(4_999);
		assert_eq!(countdown.left_ms(), 1);
		clock.advance(1);
		assert_eq!(countdown.left_ms(), 0);
		clock.advance(i64::from(i32::MAX));
		assert_eq!(countdown.left_ms(), 0);
	}

	#[test]
	fn a_limit_near_the_largest_one_never_overflows() {
		for limit in [i64::MAX, i64::MAX - 1, i64::MAX - 1_000, i64::MAX - 999]
		{
			let clock = Clock::at(1_000);
			let now = || clock.now();
			let countdown = Countdown::new(limit, &now);
			assert_eq!(countdown.left_ms(), limit);
			clock.advance(10);
			assert_eq!(countdown.left_ms(), limit - 10);
		}
	}

	#[test]
	fn a_clock_near_the_largest_one_never_overflows() {
		let clock = Clock::at(i64::MAX - 5);
		let now = || clock.now();
		let countdown = Countdown::new(i64::MAX, &now);
		clock.set(i64::MAX);
		assert_eq!(countdown.left_ms(), i64::MAX - 5);
	}

	#[test]
	fn a_zero_or_negative_limit_is_already_over() {
		let clock = Clock::at(1_000);
		let now = || clock.now();
		for limit in [0, -1, i64::MIN] {
			assert_eq!(Countdown::new(limit, &now).left_ms(), 0);
		}
	}

	#[test]
	fn a_clock_that_steps_back_never_adds_time() {
		let clock = Clock::at(1_000);
		let now = || clock.now();
		let countdown = Countdown::new(5_000, &now);
		clock.advance(-900);
		assert_eq!(countdown.left_ms(), 5_000);
		clock.set(i64::MIN);
		assert_eq!(countdown.left_ms(), 5_000);
	}
}
