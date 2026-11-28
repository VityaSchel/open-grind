use std::cell::{Cell, OnceCell, RefCell};
use std::future::Future;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2_foundation::NSString;
use objc2_ui_kit::{
	UIApplication, UIApplicationDidEnterBackgroundNotification,
	UIApplicationWillEnterForegroundNotification, UIBackgroundTaskInvalid,
};
use tauri::{AppHandle, Runtime};
use tokio::sync::oneshot;

use super::held::held;
use super::ledger::{Ledger, Purpose, Task};
use crate::uikit::{observe, on_main_thread, Observer};

const SHARED_STORAGE_TASK: &str = "Open Grind push storage";
const FAST_MODE_TASK: &str = "Open Grind Fast Mode";
const BACKGROUND_TAG: &str = "background";

pub struct BackgroundHold<R: Runtime> {
	app: AppHandle<R>,
	task: Option<Task>,
	ended: Arc<AtomicBool>,
}

impl<R: Runtime> Drop for BackgroundHold<R> {
	fn drop(&mut self) {
		let Some(task) = self.task else {
			return;
		};
		let ended = Arc::clone(&self.ended);
		on_main_thread(&self.app, BACKGROUND_TAG, move |mtm| {
			if !ended.swap(true, Ordering::SeqCst) {
				UIApplication::sharedApplication(mtm).endBackgroundTask(task);
			}
		});
	}
}

pub fn background_hold<R: Runtime>(
	app: &AppHandle<R>,
) -> impl Future<Output = BackgroundHold<R>> + Send {
	let (sender, receiver) = oneshot::channel();
	let holder = app.clone();
	on_main_thread(app, BACKGROUND_TAG, move |mtm| {
		let ended = Arc::new(AtomicBool::new(false));
		let begun = Rc::new(Cell::new(None));
		let expired = RcBlock::new({
			let ended = Arc::clone(&ended);
			let begun = Rc::clone(&begun);
			move || {
				if let (Some(mtm), Some(task)) =
					(MainThreadMarker::new(), begun.get())
				{
					if !ended.swap(true, Ordering::SeqCst) {
						UIApplication::sharedApplication(mtm)
							.endBackgroundTask(task);
					}
				}
			}
		});
		let task = UIApplication::sharedApplication(mtm)
			.beginBackgroundTaskWithName_expirationHandler(
				Some(&NSString::from_str(FAST_MODE_TASK)),
				Some(&expired),
			);
		let task = (task != unsafe { UIBackgroundTaskInvalid }).then_some(task);
		begun.set(task);
		sender
			.send(BackgroundHold {
				app: holder,
				task,
				ended,
			})
			.ok();
	});
	let unheld = app.clone();
	async move {
		receiver.await.unwrap_or(BackgroundHold {
			app: unheld,
			task: None,
			ended: Arc::new(AtomicBool::new(true)),
		})
	}
}

thread_local! {
	static LEDGER: RefCell<Ledger> = const { RefCell::new(Ledger::new()) };
	static OBSERVERS: OnceCell<[Observer; 2]> = const { OnceCell::new() };
}

pub fn install<R: Runtime>(app: &AppHandle<R>) {
	on_main_thread(app, BACKGROUND_TAG, |_| {
		OBSERVERS.with(|observers| {
			observers.get_or_init(|| unsafe {
				[
					observe(
						UIApplicationDidEnterBackgroundNotification,
						|mtm, _| backgrounded(mtm),
					),
					observe(
						UIApplicationWillEnterForegroundNotification,
						|mtm, _| foregrounded(mtm),
					),
				]
			});
		});
	});
}

pub fn deactivated<R: Runtime>(app: &AppHandle<R>) {
	on_main_thread(app, BACKGROUND_TAG, |mtm| {
		let idle = LEDGER.with_borrow_mut(Ledger::deactivated);
		end(mtm, idle);
	});
}

impl Purpose {
	pub fn hold<R: Runtime>(self, app: &AppHandle<R>) {
		on_main_thread(app, BACKGROUND_TAG, move |mtm| {
			LEDGER.with_borrow_mut(|ledger| ledger.slot(self).hold());
			protect(mtm);
		});
	}

	pub fn release<R: Runtime>(self, app: &AppHandle<R>) {
		on_main_thread(app, BACKGROUND_TAG, move |mtm| {
			let idle =
				LEDGER.with_borrow_mut(|ledger| ledger.slot(self).release());
			end(mtm, idle);
		});
	}

	fn begin(self, mtm: MainThreadMarker) -> Option<Task> {
		let begun = Rc::new(Cell::new(None));
		let expired = RcBlock::new({
			let begun = Rc::clone(&begun);
			move || self.expire(begun.get())
		});
		let task = UIApplication::sharedApplication(mtm)
			.beginBackgroundTaskWithName_expirationHandler(
				Some(&NSString::from_str(self.task_name())),
				Some(&expired),
			);
		if task == unsafe { UIBackgroundTaskInvalid } {
			return None;
		}
		begun.set(Some(task));
		Some(task)
	}

	fn expire(self, task: Option<Task>) {
		let (Some(mtm), Some(task)) = (MainThreadMarker::new(), task) else {
			return;
		};
		let expired =
			LEDGER.with_borrow_mut(|ledger| ledger.slot(self).expired(task));
		end(mtm, expired);
	}
}

pub fn while_held<T>(
	mtm: MainThreadMarker,
	work: impl FnOnce() -> T,
) -> Option<T> {
	let running: Rc<Cell<Option<Task>>> = Rc::default();
	let expired = RcBlock::new({
		let running = Rc::clone(&running);
		move || {
			if let (Some(mtm), Some(task)) =
				(MainThreadMarker::new(), running.take())
			{
				UIApplication::sharedApplication(mtm).endBackgroundTask(task);
			}
		}
	});
	let application = UIApplication::sharedApplication(mtm);
	held(
		|| {
			let task = application
				.beginBackgroundTaskWithName_expirationHandler(
					Some(&NSString::from_str(SHARED_STORAGE_TASK)),
					Some(&expired),
				);
			if task == unsafe { UIBackgroundTaskInvalid } {
				return None;
			}
			running.set(Some(task));
			Some(task)
		},
		work,
		|_| {
			if let Some(task) = running.take() {
				application.endBackgroundTask(task);
			}
		},
	)
}

fn backgrounded(mtm: MainThreadMarker) {
	LEDGER.with_borrow_mut(Ledger::backgrounded);
	protect(mtm);
}

fn foregrounded(mtm: MainThreadMarker) {
	let idle = LEDGER.with_borrow_mut(Ledger::deactivated);
	end(mtm, idle);
	protect(mtm);
}

fn protect(mtm: MainThreadMarker) {
	for purpose in LEDGER.with_borrow(Ledger::unprotected) {
		if let Some(task) = purpose.begin(mtm) {
			LEDGER.with_borrow_mut(|ledger| ledger.slot(purpose).begun(task));
		}
	}
}

fn end(mtm: MainThreadMarker, task: Option<Task>) {
	if let Some(task) = task {
		UIApplication::sharedApplication(mtm).endBackgroundTask(task);
	}
}
