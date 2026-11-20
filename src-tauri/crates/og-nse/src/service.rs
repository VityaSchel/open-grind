use std::ptr::NonNull;

use block2::DynBlock;
use objc2_user_notifications::{UNNotificationContent, UNNotificationRequest};

#[no_mangle]
pub extern "C" fn og_nse_did_receive(
	request: &UNNotificationRequest,
	content_handler: &DynBlock<dyn Fn(NonNull<UNNotificationContent>)>,
) {
	let content = request.content();
	content_handler.call((NonNull::from(&*content),));
}

#[no_mangle]
pub extern "C" fn og_nse_time_will_expire() {}
