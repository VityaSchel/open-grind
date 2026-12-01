use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use tokio::sync::watch;
use tokio::time::{interval_at, timeout, Instant, MissedTickBehavior};

use super::session::{Ending, Session, Stage};
use super::{EndReason, Events, VoiceEvent};
use crate::upload::file::signed_in_as;

pub(super) const TICK: Duration = Duration::from_millis(250);
pub(super) const LEVEL_EVERY: Duration = Duration::from_millis(50);
pub(super) const PING_EVERY: Duration = Duration::from_secs(2);
pub(super) const BEGIN_DEADLINE: Duration = Duration::from_secs(3);
pub(super) const PAGE_DEADLINE: Duration = Duration::from_secs(20);
pub(super) const PAGE_CEILING: Duration = Duration::from_secs(45);
pub(super) const NO_PCM: Duration = Duration::from_millis(1500);
pub(super) const CLOCK_JUMP: Duration = Duration::from_secs(5);
const CLOSE_PATIENCE: Duration = Duration::from_secs(1);

pub(super) trait MainThread: Send + Sync + 'static {
	fn prove_alive(&self, alive: Arc<AtomicBool>);
}

pub(super) trait WallClock: Send + Sync + 'static {
	fn now(&self) -> SystemTime;
}

pub(super) struct SystemWallClock;

impl WallClock for SystemWallClock {
	fn now(&self) -> SystemTime {
		SystemTime::now()
	}
}

#[derive(Default)]
struct Probe(Option<Arc<AtomicBool>>);

impl Probe {
	fn answered_since_last_asked(
		&mut self,
		main_thread: &dyn MainThread,
	) -> bool {
		let answered = self
			.0
			.as_ref()
			.is_some_and(|alive| alive.load(Ordering::SeqCst));
		if answered || self.0.is_none() {
			let alive = Arc::new(AtomicBool::new(false));
			main_thread.prove_alive(alive.clone());
			self.0 = Some(alive);
		}
		answered
	}
}

struct Reading {
	at: Instant,
	wall: SystemTime,
	stage: Stage,
	heard: u64,
	answers: u64,
	main_thread_alive: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
	Healthy,
	Ping,
	End(EndReason),
}

struct Vitals {
	last_at: Instant,
	last_wall: SystemTime,
	ready_at: Instant,
	heard: u64,
	unheard_for: Duration,
	answers: u64,
	answered_at: Instant,
	unanswered_for: Duration,
	pinged_at: Instant,
	ping_pending: bool,
}

impl Vitals {
	fn new(reading: &Reading) -> Self {
		Self {
			last_at: reading.at,
			last_wall: reading.wall,
			ready_at: reading.at,
			heard: reading.heard,
			unheard_for: Duration::ZERO,
			answers: reading.answers,
			answered_at: reading.at,
			unanswered_for: Duration::ZERO,
			pinged_at: reading.at,
			ping_pending: false,
		}
	}

	fn check(&mut self, reading: &Reading) -> Verdict {
		let passed = reading.at.saturating_duration_since(self.last_at);
		let wall_passed = reading.wall.duration_since(self.last_wall);
		self.last_at = reading.at;
		self.last_wall = reading.wall;

		let jumped = match wall_passed {
			Ok(wall) => wall.abs_diff(passed) > CLOCK_JUMP,
			Err(backwards) => backwards.duration() + passed > CLOCK_JUMP,
		};
		let slept = jumped || passed > TICK + CLOCK_JUMP;
		if slept && reading.stage.is_capturing() {
			return Verdict::End(EndReason::Interrupted);
		}

		let witnessed = passed.min(2 * TICK);
		self.hear(reading, witnessed);
		self.listen_to_page(reading, witnessed);
		self.judge(reading)
	}

	fn hear(&mut self, reading: &Reading, witnessed: Duration) {
		if reading.heard == self.heard {
			self.unheard_for += witnessed;
		} else {
			self.heard = reading.heard;
			self.unheard_for = Duration::ZERO;
		}
	}

	fn listen_to_page(&mut self, reading: &Reading, witnessed: Duration) {
		if reading.answers != self.answers {
			self.answers = reading.answers;
			self.answered_at = reading.at;
			self.unanswered_for = Duration::ZERO;
			self.ping_pending = false;
		} else if reading.main_thread_alive {
			self.unanswered_for += witnessed;
		}
	}

	fn judge(&mut self, reading: &Reading) -> Verdict {
		let since =
			|earlier: Instant| reading.at.saturating_duration_since(earlier);
		match reading.stage {
			Stage::Ready | Stage::Live => {
				if self.unheard_for >= NO_PCM {
					return Verdict::End(EndReason::DeviceLost);
				}
			}
			Stage::Opening
			| Stage::Full
			| Stage::Finishing
			| Stage::Finished
			| Stage::Ended(_) => return Verdict::Healthy,
		}
		if reading.stage == Stage::Ready
			&& since(self.ready_at) >= BEGIN_DEADLINE
		{
			return Verdict::End(EndReason::Unresponsive);
		}
		if self.unanswered_for >= PAGE_DEADLINE
			|| since(self.answered_at) >= PAGE_CEILING
		{
			return Verdict::End(EndReason::Unresponsive);
		}
		if !self.ping_pending && since(self.pinged_at) >= PING_EVERY {
			self.pinged_at = reading.at;
			self.ping_pending = true;
			return Verdict::Ping;
		}
		Verdict::Healthy
	}
}

pub(super) struct Supervision {
	pub session: Arc<Session>,
	pub events: Events,
	pub main_thread: Arc<dyn MainThread>,
	pub wall_clock: Arc<dyn WallClock>,
	pub sessions: watch::Receiver<Option<grindr::Session>>,
}

struct Farewell {
	session: Arc<Session>,
	events: Events,
}

impl Drop for Farewell {
	fn drop(&mut self) {
		self.session.end(Ending::Stopped(EndReason::Failed));
		if let Stage::Ended(Ending::Stopped(reason)) = self.session.stage() {
			(self.events)(VoiceEvent::Ended { reason });
		}
	}
}

pub(super) async fn supervise(supervision: Supervision) {
	let Supervision {
		session,
		events,
		main_thread,
		wall_clock,
		mut sessions,
	} = supervision;
	let _farewell = Farewell {
		session: session.clone(),
		events: events.clone(),
	};
	let mut probe = Probe::default();
	let mut read = |at: Instant| Reading {
		at,
		wall: wall_clock.now(),
		stage: session.stage(),
		heard: session.buffers_heard(),
		answers: session.page_answers(),
		main_thread_alive: probe.answered_since_last_asked(&*main_thread),
	};
	let mut vitals = Vitals::new(&read(Instant::now()));
	let mut ticks = interval_at(Instant::now() + TICK, TICK);
	ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
	let mut levels = interval_at(Instant::now() + LEVEL_EVERY, LEVEL_EVERY);
	levels.set_missed_tick_behavior(MissedTickBehavior::Delay);
	let mut page_keeps_up = false;
	let mut told_about_the_limit = false;

	while !session.stage().is_over() {
		let full = session.stage() == Stage::Full;
		if full && !told_about_the_limit {
			told_about_the_limit = true;
			if let Some(closing) = session.release() {
				let _ = timeout(CLOSE_PATIENCE, closing).await;
			}
			events(VoiceEvent::Limit);
		}
		tokio::select! {
			biased;
			() = session.woken() => {}
			_ = sessions.wait_for(|current| {
				!signed_in_as(current, session.profile_id())
			}) => {
				session.end(Ending::Stopped(EndReason::SignedOut));
			}
			_ = ticks.tick(), if !full => {
				let reading = read(Instant::now());
				page_keeps_up = reading.main_thread_alive;
				match vitals.check(&reading) {
					Verdict::Healthy => {}
					Verdict::Ping => events(VoiceEvent::Ping),
					Verdict::End(reason) => {
						session.end(Ending::Stopped(reason));
					}
				}
			}
			_ = levels.tick(), if !full => {
				let wanted = page_keeps_up && session.stage() == Stage::Live;
				let heard = session.take_loudness();
				if let Some(rms) = heard.filter(|_| wanted) {
					events(VoiceEvent::Level { rms });
				}
			}
		}
	}
}
