use std::sync::OnceLock;

use block2::DynBlock;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, AllocAnyThread, MainThreadMarker};
use objc2_user_notifications::{
	UNNotification, UNNotificationPresentationOptions, UNNotificationResponse,
	UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

use super::delivery::{self, IosDelivery};
use super::{direct, helper};
use crate::background_task::while_held;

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
			notification: &UNNotification,
			completion: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
		) {
			let presented = match delivery::this_build() {
				Some(IosDelivery::Direct) => direct::presentation(notification),
				Some(IosDelivery::Helper) | None => {
					UNNotificationPresentationOptions::empty()
				}
			};
			completion.call((presented,));
		}

		#[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
		fn did_receive(
			&self,
			_center: &UNUserNotificationCenter,
			response: &UNNotificationResponse,
			completion: &DynBlock<dyn Fn()>,
		) {
			match delivery::this_build() {
				Some(IosDelivery::Direct) => direct::tapped(response),
				Some(IosDelivery::Helper) | None => {}
			}
			completion.call(());
		}
	}
);

pub fn prepare_shared_storage() {
	let Some(mtm) = MainThreadMarker::new() else {
		tracing::warn!("[push] the shared storage left the main thread");
		return;
	};
	let Some(group) = push_store::shared_group() else {
		tracing::warn!("[push] the app group container is unavailable");
		return;
	};
	match while_held(mtm, || group.open_for_app()) {
		Some(Ok(_)) => {}
		Some(Err(error)) => tracing::warn!("[push] {error}"),
		None => tracing::warn!("[push] no background time for shared storage"),
	}
}

pub fn install() {
	static DELEGATE: OnceLock<Retained<Delegate>> = OnceLock::new();
	let delegate =
		DELEGATE.get_or_init(|| unsafe { msg_send![Delegate::alloc(), init] });
	UNUserNotificationCenter::currentNotificationCenter()
		.setDelegate(Some(ProtocolObject::from_ref(&**delegate)));
}

pub async fn refreshed() -> bool {
	let refreshed = match delivery::this_build() {
		Some(IosDelivery::Direct) => direct::refreshed().await,
		Some(IosDelivery::Helper) => helper::ios::refreshed().await,
		None => Some(true),
	};
	refreshed.unwrap_or(false)
}
