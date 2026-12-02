use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use super::tokens::Spawner;

pub(super) struct Finisher<F> {
	finish: F,
	finished: AtomicBool,
}

impl<F: Fn(bool)> Finisher<F> {
	pub(super) fn new(finish: F) -> Arc<Finisher<F>> {
		Arc::new(Finisher {
			finish,
			finished: AtomicBool::new(false),
		})
	}

	pub(super) fn finish(&self, success: bool) {
		if !self.finished.swap(true, Ordering::SeqCst) {
			(self.finish)(success);
		}
	}

	pub(super) fn expiry(self: &Arc<Self>) -> impl Fn() + 'static
	where
		F: 'static,
	{
		let finisher: Weak<Finisher<F>> = Arc::downgrade(self);
		move || {
			if let Some(finisher) = finisher.upgrade() {
				finisher.finish(false);
			}
		}
	}
}

struct FinishOnDrop<F: Fn(bool)> {
	finisher: Arc<Finisher<F>>,
	success: bool,
}

impl<F: Fn(bool)> Drop for FinishOnDrop<F> {
	fn drop(&mut self) {
		self.finisher.finish(self.success);
	}
}

pub(super) fn finish_when_done<F>(
	spawner: &impl Spawner,
	finisher: Arc<Finisher<F>>,
	work: impl Future<Output = bool> + Send + 'static,
) where
	F: Fn(bool) + Send + Sync + 'static,
{
	spawner.spawn(async move {
		let mut finishing = FinishOnDrop {
			finisher,
			success: false,
		};
		finishing.success = work.await;
	});
}

#[cfg(test)]
mod tests {
	use std::future::pending;
	use std::sync::Mutex;
	use std::time::Duration;

	use super::*;
	use crate::api::push::helper::test_support::TokioSpawner;

	fn recording() -> (Arc<Mutex<Vec<bool>>>, impl Fn(bool) + Send + Sync) {
		let finished = Arc::new(Mutex::new(Vec::new()));
		let into = Arc::clone(&finished);
		(finished, move |success| into.lock().unwrap().push(success))
	}

	#[tokio::test]
	async fn the_task_finishes_once_with_the_work_s_answer() {
		let (finished, finish) = recording();
		let finisher = Finisher::new(finish);
		finish_when_done(&TokioSpawner, Arc::clone(&finisher), async { true });
		tokio::time::sleep(Duration::from_millis(1)).await;
		finisher.finish(false);
		assert_eq!(*finished.lock().unwrap(), [true]);
	}

	#[tokio::test(start_paused = true)]
	async fn handing_the_work_over_returns_at_once_and_expiry_finishes_it() {
		let (finished, finish) = recording();
		let finisher = Finisher::new(finish);
		finish_when_done(&TokioSpawner, Arc::clone(&finisher), async {
			pending::<()>().await;
			true
		});
		assert!(finished.lock().unwrap().is_empty());
		finisher.finish(false);
		tokio::time::sleep(Duration::from_secs(60)).await;
		assert_eq!(*finished.lock().unwrap(), [false]);
	}

	#[tokio::test]
	async fn the_expiry_handler_keeps_nothing_alive_once_the_work_finished() {
		let task = Arc::new(());
		let held = Arc::clone(&task);
		let finisher = Finisher::new(move |_| {
			let _ = &held;
		});
		let expired = finisher.expiry();
		finish_when_done(&TokioSpawner, finisher, async { true });
		for _ in 0..10 {
			tokio::task::yield_now().await;
		}
		assert_eq!(Arc::strong_count(&task), 1);
		expired();
	}

	#[tokio::test(start_paused = true)]
	async fn the_expiry_handler_finishes_work_still_running() {
		let (finished, finish) = recording();
		let finisher = Finisher::new(finish);
		let expired = finisher.expiry();
		finish_when_done(&TokioSpawner, finisher, async {
			pending::<()>().await;
			true
		});
		expired();
		assert_eq!(*finished.lock().unwrap(), [false]);
	}

	#[tokio::test]
	async fn work_that_panics_still_finishes_the_task_unsuccessfully() {
		let (finished, finish) = recording();
		let finisher = Finisher::new(finish);
		finish_when_done(&TokioSpawner, finisher, async {
			panic!("the refresh failed");
		});
		for _ in 0..10 {
			tokio::task::yield_now().await;
		}
		assert_eq!(*finished.lock().unwrap(), [false]);
	}
}
