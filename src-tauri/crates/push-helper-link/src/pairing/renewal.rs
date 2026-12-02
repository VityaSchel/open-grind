const WAITS_SECONDS: [i64; 4] = [15 * 60, 30 * 60, 60 * 60, 2 * 60 * 60];
const LONGEST_WAIT_SECONDS: i64 = 4 * 60 * 60;
const UNANSWERED_BEFORE_PAIR_AGAIN: u8 = 2;
const UNANSWERED_SECONDS_BEFORE_PAIR_AGAIN: i64 = 24 * 60 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Renewal {
	pub tries: u8,
	pub next_try: i64,
	pub unanswered: Option<Unanswered>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unanswered {
	pub renewals: u8,
	pub since: i64,
}

impl Renewal {
	pub(super) const UNTRIED: Renewal = Renewal {
		tries: 0,
		next_try: 0,
		unanswered: None,
	};

	pub(super) fn due(&self, now: i64) -> bool {
		self.remaining_wait(now) == 0
	}

	pub(super) fn given_up(&self, now: i64) -> bool {
		self.unanswered.is_some_and(|unanswered| {
			unanswered.renewals >= UNANSWERED_BEFORE_PAIR_AGAIN
				&& now.saturating_sub(unanswered.since)
					>= UNANSWERED_SECONDS_BEFORE_PAIR_AGAIN
		})
	}

	pub(super) fn tried(self, now: i64) -> Renewal {
		let unanswered = match self.unanswered {
			Some(Unanswered { renewals, since }) => Unanswered {
				renewals: renewals.saturating_add(1),
				since: since.min(now),
			},
			None => Unanswered {
				renewals: 1,
				since: now,
			},
		};
		Renewal {
			tries: self.tries.saturating_add(1),
			next_try: now.saturating_add(wait_after(self.tries)),
			unanswered: Some(unanswered),
		}
	}

	pub(super) fn put_off(
		self,
		retry_after_seconds: Option<i64>,
		now: i64,
	) -> Renewal {
		let wait = self
			.remaining_wait(now)
			.max(retry_after_seconds.unwrap_or(0));
		Renewal {
			tries: self.tries,
			next_try: now.saturating_add(wait),
			unanswered: None,
		}
	}

	fn remaining_wait(&self, now: i64) -> i64 {
		let wait = self.next_try.saturating_sub(now);
		if (1..=LONGEST_WAIT_SECONDS).contains(&wait) {
			wait
		} else {
			0
		}
	}
}

fn wait_after(earlier_tries: u8) -> i64 {
	WAITS_SECONDS
		.get(usize::from(earlier_tries))
		.copied()
		.unwrap_or(LONGEST_WAIT_SECONDS)
}
