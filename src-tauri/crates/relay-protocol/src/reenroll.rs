pub const FIRST_TRY_MS: i64 = 60_000;
pub const FIRST_TRY_SPREAD_MS: i64 = 240_000;
pub const FIRST_BACKOFF_MS: i64 = 60_000;
pub const BACKOFF_DOUBLINGS: i64 = 5;
pub const REENROLL_WINDOW_SECONDS: i64 = 4 * 60 * 60;
const MS_PER_SECOND: i64 = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReenrollRun {
	pub number: i64,
	pub since: i64,
	pub tries: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retrying {
	pub run: ReenrollRun,
	pub asked_ms: Option<i64>,
	pub now_seconds: i64,
}

pub struct ReenrollPlan<R> {
	random: R,
}

impl<R: Fn() -> f64> ReenrollPlan<R> {
	pub fn new(random: R) -> ReenrollPlan<R> {
		ReenrollPlan { random }
	}

	pub fn first_try_delay_ms(&self) -> i64 {
		FIRST_TRY_MS.saturating_add(self.share_of(FIRST_TRY_SPREAD_MS))
	}

	pub fn retry_delay_ms(
		&self,
		Retrying {
			run,
			asked_ms,
			now_seconds,
		}: Retrying,
	) -> Option<i64> {
		let asked = asked_ms.map_or(0, |asked| self.no_sooner_than(asked));
		let delay = self.backoff_ms(run.tries).max(asked);
		let tried_at = now_seconds.saturating_add(delay / MS_PER_SECOND);
		(tried_at <= run.since.saturating_add(REENROLL_WINDOW_SECONDS))
			.then_some(delay)
	}

	fn backoff_ms(&self, tries: i64) -> i64 {
		let doublings = tries.clamp(0, BACKOFF_DOUBLINGS);
		let full = FIRST_BACKOFF_MS << doublings;
		(full / 2).saturating_add(self.share_of(full))
	}

	fn no_sooner_than(&self, asked_ms: i64) -> i64 {
		let asked_ms = asked_ms.max(0);
		asked_ms.saturating_add(self.share_of(asked_ms / 2))
	}

	fn share_of(&self, whole: i64) -> i64 {
		let fraction = (self.random)().clamp(0.0, 1.0);
		(fraction * whole as f64) as i64
	}
}

pub fn first_try_pending(run: &ReenrollRun, now_seconds: i64) -> bool {
	let waited = now_seconds.saturating_sub(run.since);
	let longest = (FIRST_TRY_MS + FIRST_TRY_SPREAD_MS) / MS_PER_SECOND;
	run.tries == 0 && (0..longest).contains(&waited)
}

pub(crate) fn within_window(run: &ReenrollRun, now_seconds: i64) -> bool {
	now_seconds <= run.since.saturating_add(REENROLL_WINDOW_SECONDS)
}

#[cfg(test)]
mod tests;
