use std::sync::OnceLock;

use block2::DynBlock;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, AllocAnyThread};
use objc2_user_notifications::{
	UNNotification, UNNotificationPresentationOptions, UNNotificationResponse,
	UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

define_class!(
	#[unsafe(super(NSObject))]
	#[name = "OpenGrindNotificationDelegate"]
	struct Delegate;

	unsafe impl NSObjectProtocol for Delegate {}

	unsafe impl UNUserNotificationCenterDelegate for Delegate {
		#[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
		fn will_present(
			&self,
			_center: &UNUserNotificationCenter,
			_notification: &UNNotification,
			completion: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
		) {
			completion.call((UNNotificationPresentationOptions::empty(),));
		}

		#[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
		fn did_receive(
			&self,
			_center: &UNUserNotificationCenter,
			_response: &UNNotificationResponse,
			completion: &DynBlock<dyn Fn()>,
		) {
			completion.call(());
		}
	}
);

pub fn prepare_shared_storage() {
	let Some(group) = push_store::shared_group() else {
		tracing::warn!("[push] the app group container is unavailable");
		return;
	};
	if let Err(error) = group.open_for_app() {
		tracing::warn!("[push] {error}");
	}
}

pub fn install() {
	static DELEGATE: OnceLock<Retained<Delegate>> = OnceLock::new();
	let delegate =
		DELEGATE.get_or_init(|| unsafe { msg_send![Delegate::alloc(), init] });
	UNUserNotificationCenter::currentNotificationCenter()
		.setDelegate(Some(ProtocolObject::from_ref(&**delegate)));
}
