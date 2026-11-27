use std::future::Future;
use std::pin::Pin;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

pub(crate) static GRINDR_LANE: GrindrLane = GrindrLane::idle();

pub(crate) struct GrindrLane {
	state: Mutex<LaneState>,
}

struct LaneState {
	held: bool,
	waiting: Vec<Waker>,
}

impl GrindrLane {
	const fn idle() -> GrindrLane {
		GrindrLane {
			state: Mutex::new(LaneState {
				held: false,
				waiting: Vec::new(),
			}),
		}
	}

	#[cfg(test)]
	pub(crate) const fn new() -> GrindrLane {
		GrindrLane::idle()
	}

	pub(crate) fn enter(&self) -> Entering<'_> {
		Entering { lane: self }
	}

	fn state(&self) -> MutexGuard<'_, LaneState> {
		self.state.lock().unwrap_or_else(PoisonError::into_inner)
	}
}

pub(crate) struct Entering<'a> {
	lane: &'a GrindrLane,
}

impl<'a> Future for Entering<'a> {
	type Output = InLane<'a>;

	fn poll(
		self: Pin<&mut Self>,
		context: &mut Context<'_>,
	) -> Poll<InLane<'a>> {
		let mut state = self.lane.state();
		if !state.held {
			state.held = true;
			return Poll::Ready(InLane { lane: self.lane });
		}
		if !state
			.waiting
			.iter()
			.any(|waiting| waiting.will_wake(context.waker()))
		{
			state.waiting.push(context.waker().clone());
		}
		Poll::Pending
	}
}

pub(crate) struct InLane<'a> {
	lane: &'a GrindrLane,
}

impl Drop for InLane<'_> {
	fn drop(&mut self) {
		let waiting = {
			let mut state = self.lane.state();
			state.held = false;
			std::mem::take(&mut state.waiting)
		};
		for waiter in waiting {
			waiter.wake();
		}
	}
}

#[cfg(test)]
mod tests {
	use std::future::Future;
	use std::pin::pin;
	use std::sync::atomic::{AtomicUsize, Ordering};
	use std::sync::Arc;
	use std::task::{Context, Wake, Waker};

	use super::GrindrLane;
	use crate::test_support::{poll_once, ready_now};

	struct CountingWaker {
		wakes: AtomicUsize,
	}

	impl Wake for CountingWaker {
		fn wake(self: Arc<Self>) {
			self.wakes.fetch_add(1, Ordering::SeqCst);
		}
	}

	#[test]
	fn leaving_the_lane_wakes_the_caller_waiting_for_it() {
		let lane = GrindrLane::new();
		let first = ready_now(lane.enter());
		let counting = Arc::new(CountingWaker {
			wakes: AtomicUsize::new(0),
		});
		let waker = Waker::from(Arc::clone(&counting));
		let mut second = pin!(lane.enter());
		assert!(second
			.as_mut()
			.poll(&mut Context::from_waker(&waker))
			.is_pending());
		assert_eq!(counting.wakes.load(Ordering::SeqCst), 0);
		drop(first);
		assert_eq!(counting.wakes.load(Ordering::SeqCst), 1);
	}

	#[test]
	fn one_caller_holds_the_lane_and_the_next_gets_it_once_it_is_left() {
		let lane = GrindrLane::new();
		let first = ready_now(lane.enter());
		let mut second = pin!(lane.enter());
		assert!(poll_once(second.as_mut()).is_pending());
		drop(first);
		assert!(poll_once(second.as_mut()).is_ready());
	}

	#[test]
	fn a_caller_that_gives_up_waiting_leaves_the_lane_to_the_others() {
		let lane = GrindrLane::new();
		let first = ready_now(lane.enter());
		let mut gave_up = Box::pin(lane.enter());
		assert!(poll_once(gave_up.as_mut()).is_pending());
		drop(gave_up);
		drop(first);
		drop(ready_now(lane.enter()));
	}
}
