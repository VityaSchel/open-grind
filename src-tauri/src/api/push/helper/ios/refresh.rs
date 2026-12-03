use std::ffi::{c_char, c_int, c_void, CStr};
use std::ptr::{self, NonNull};
use std::sync::Arc;

use block2::RcBlock;
use objc2::msg_send;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_foundation::{NSDate, NSString};

use super::TauriSpawner;
use crate::api::push::helper::finish::{finish_when_done, Finisher};
use crate::api::push::helper::rules::REFRESH_TASK;

struct RunningTask(Retained<AnyObject>);

unsafe impl Send for RunningTask {}

unsafe impl Sync for RunningTask {}

impl RunningTask {
	fn complete(&self, success: bool) {
		let () = unsafe {
			msg_send![&*self.0, setTaskCompletedWithSuccess: Bool::new(success)]
		};
	}
}

const BACKGROUND_TASKS: &CStr =
	c"/System/Library/Frameworks/BackgroundTasks.framework/BackgroundTasks";
const LOAD_LAZILY: c_int = 0x1;

extern "C" {
	fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
}

fn class(name: &CStr) -> Option<&'static AnyClass> {
	if unsafe { dlopen(BACKGROUND_TASKS.as_ptr(), LOAD_LAZILY) }.is_null() {
		return None;
	}
	AnyClass::get(name)
}

fn scheduler() -> Option<Retained<AnyObject>> {
	let scheduler = class(c"BGTaskScheduler")?;
	unsafe { msg_send![scheduler, sharedScheduler] }
}

pub fn register() {
	let Some(scheduler) = scheduler() else {
		tracing::warn!("[push-helper] background tasks are unavailable");
		return;
	};
	let launch = RcBlock::new(|task: NonNull<AnyObject>| {
		if let Some(task) = unsafe { Retained::retain(task.as_ptr()) } {
			run(task);
		}
	});
	let identifier = NSString::from_str(REFRESH_TASK);
	let registered: Bool = unsafe {
		msg_send![
			&scheduler,
			registerForTaskWithIdentifier: &*identifier,
			usingQueue: ptr::null_mut::<AnyObject>(),
			launchHandler: &*launch
		]
	};
	if !registered.as_bool() {
		tracing::warn!("[push-helper] the refresh task was not registered");
	}
}

fn run(task: Retained<AnyObject>) {
	let running = Arc::new(RunningTask(task));
	let completing = Arc::clone(&running);
	let finisher = Finisher::new(move |success| completing.complete(success));
	let expiration = RcBlock::new(finisher.expiry());
	let () =
		unsafe { msg_send![&*running.0, setExpirationHandler: &*expiration] };
	finish_when_done(&TauriSpawner, finisher, async {
		crate::api::push::ios::refreshed().await
	});
}

pub(in crate::api::push) fn submit(due_seconds: i64) {
	let (Some(scheduler), Some(request_class)) =
		(scheduler(), class(c"BGAppRefreshTaskRequest"))
	else {
		return;
	};
	let identifier = NSString::from_str(REFRESH_TASK);
	let () = unsafe {
		msg_send![&scheduler, cancelTaskRequestWithIdentifier: &*identifier]
	};
	let allocated: Allocated<AnyObject> =
		unsafe { msg_send![request_class, alloc] };
	let request: Option<Retained<AnyObject>> =
		unsafe { msg_send![allocated, initWithIdentifier: &*identifier] };
	let Some(request) = request else {
		return;
	};
	let due = NSDate::dateWithTimeIntervalSince1970(due_seconds as f64);
	let () = unsafe { msg_send![&request, setEarliestBeginDate: &*due] };
	let submitted: Bool = unsafe {
		msg_send![
			&scheduler,
			submitTaskRequest: &*request,
			error: ptr::null_mut::<*mut AnyObject>()
		]
	};
	if !submitted.as_bool() {
		tracing::warn!("[push-helper] the refresh request was refused");
	}
}
