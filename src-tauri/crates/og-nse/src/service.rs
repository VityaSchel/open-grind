use std::ptr::NonNull;
use std::time::{SystemTime, UNIX_EPOCH};

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2_foundation::{NSArray, NSDictionary, NSMutableCopying, NSString};
use objc2_user_notifications::{
	UNMutableNotificationContent, UNNotification, UNNotificationContent,
	UNNotificationInterruptionLevel, UNNotificationRequest,
	UNNotificationSound, UNUserNotificationCenter,
};
use push_store::{shared_group, Unavailable};
use relay_protocol::PushKind;

use crate::pipeline::{
	receive, to_remove, Delivered, DeliveredNotification, Delivery, Dismissal,
	Handled, Outcome, Quiet, Shown, HOUSEKEEPING_THREAD,
};
use crate::words::Words;

const RECORD_KEY: &str = "c";
const SENDER_KEY: &str = "og.sender";
const NOTIFICATION_KEY: &str = "og.notification";
const MESSAGE_CATEGORY: &str = "og.message";
const TAP_CATEGORY: &str = "og.tap";

type ContentHandler = DynBlock<dyn Fn(NonNull<UNNotificationContent>)>;

#[no_mangle]
pub extern "C" fn og_nse_did_receive(
	request: &UNNotificationRequest,
	content_handler: &ContentHandler,
) {
	let original = request.content();
	let record = text(&original.userInfo(), RECORD_KEY);
	let Handled { outcome, words } = receive(Delivery {
		record: record.as_deref(),
		group: shared_group()
			.ok_or(Unavailable)
			.and_then(|group| group.open_for_extension()),
		now_seconds: now_seconds(),
	});
	let content = match &outcome {
		Outcome::Original => original,
		Outcome::Show(shown) => shown_content(ShownContent {
			original: &original,
			shown,
			record: record.as_deref(),
		}),
		Outcome::Quiet(_) => quiet_content(QuietContent {
			original: &original,
			words,
			record: record.as_deref(),
		}),
	};
	let dismissal = match outcome {
		Outcome::Quiet(Quiet::Dismissed(dismissal)) => Some(dismissal),
		_ => None,
	};
	tidy_then_deliver(dismissal, content, content_handler.copy());
}

#[no_mangle]
pub extern "C" fn og_nse_time_will_expire() {}

fn now_seconds() -> i64 {
	SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.map_or(0, |elapsed| {
			i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
		})
}

fn text(user_info: &NSDictionary, key: &str) -> Option<String> {
	let value = user_info.objectForKey(&NSString::from_str(key))?;
	Some(value.downcast::<NSString>().ok()?.to_string())
}

struct ShownContent<'a> {
	original: &'a UNNotificationContent,
	shown: &'a Shown,
	record: Option<&'a str>,
}

fn shown_content(
	ShownContent {
		original,
		shown,
		record,
	}: ShownContent<'_>,
) -> Retained<UNNotificationContent> {
	let content = original.mutableCopy();
	content.setTitle(&NSString::from_str(&shown.title));
	content.setBody(&NSString::from_str(&shown.body));
	content.setThreadIdentifier(&NSString::from_str(&shown.thread));
	content.setCategoryIdentifier(&NSString::from_str(match shown.kind {
		PushKind::Message => MESSAGE_CATEGORY,
		PushKind::Tap => TAP_CATEGORY,
	}));
	content.setInterruptionLevel(UNNotificationInterruptionLevel::Active);
	content.setSound(Some(&UNNotificationSound::defaultSound()));
	set_user_info(
		&content,
		&[
			(RECORD_KEY, record),
			(NOTIFICATION_KEY, Some(&shown.notification_id)),
			(SENDER_KEY, shown.sender_id.as_deref()),
		],
	);
	content.into_super()
}

struct QuietContent<'a> {
	original: &'a UNNotificationContent,
	words: Words,
	record: Option<&'a str>,
}

fn quiet_content(
	QuietContent {
		original,
		words,
		record,
	}: QuietContent<'_>,
) -> Retained<UNNotificationContent> {
	let content = original.mutableCopy();
	content.setBody(&NSString::from_str(&words.fallback()));
	content.setThreadIdentifier(&NSString::from_str(HOUSEKEEPING_THREAD));
	content.setCategoryIdentifier(&NSString::from_str(HOUSEKEEPING_THREAD));
	content.setInterruptionLevel(UNNotificationInterruptionLevel::Passive);
	content.setRelevanceScore(0.0);
	content.setSound(None);
	set_user_info(&content, &[(RECORD_KEY, record)]);
	content.into_super()
}

fn set_user_info(
	content: &UNMutableNotificationContent,
	entries: &[(&str, Option<&str>)],
) {
	let (keys, values): (Vec<_>, Vec<_>) = entries
		.iter()
		.filter_map(|(key, value)| {
			Some((NSString::from_str(key), NSString::from_str((*value)?)))
		})
		.unzip();
	let keys: Vec<&NSString> = keys.iter().map(|key| &**key).collect();
	let values: Vec<&NSString> = values.iter().map(|value| &**value).collect();
	let user_info = NSDictionary::from_slices(&keys, &values);
	unsafe {
		content
			.setUserInfo(&Retained::cast_unchecked::<NSDictionary>(user_info));
	}
}

fn delivered_text(notification: &UNNotification, key: &str) -> Option<String> {
	text(&notification.request().content().userInfo(), key)
}

fn tidy_then_deliver(
	dismissal: Option<Dismissal>,
	content: Retained<UNNotificationContent>,
	content_handler: RcBlock<dyn Fn(NonNull<UNNotificationContent>)>,
) {
	let finish =
		RcBlock::new(move |notifications: NonNull<NSArray<UNNotification>>| {
			let notifications = unsafe { notifications.as_ref() };
			let entries: Vec<(String, String, Option<String>, Option<String>)> =
				notifications
					.iter()
					.map(|notification| {
						let request = notification.request();
						(
							request.identifier().to_string(),
							request.content().threadIdentifier().to_string(),
							delivered_text(&notification, SENDER_KEY),
							delivered_text(&notification, NOTIFICATION_KEY),
						)
					})
					.collect();
			let delivered: Vec<DeliveredNotification<'_>> = entries
				.iter()
				.map(|(identifier, thread, sender_id, notification_id)| {
					DeliveredNotification {
						identifier,
						delivered: Delivered {
							thread,
							sender_id: sender_id.as_deref(),
							notification_id: notification_id.as_deref(),
						},
					}
				})
				.collect();
			let stale: Vec<Retained<NSString>> =
				to_remove(&delivered, dismissal.as_ref())
					.into_iter()
					.map(NSString::from_str)
					.collect();
			if !stale.is_empty() {
				UNUserNotificationCenter::currentNotificationCenter()
					.removeDeliveredNotificationsWithIdentifiers(
						&NSArray::from_retained_slice(&stale),
					);
			}
			content_handler.call((NonNull::from(&*content),));
		});
	UNUserNotificationCenter::currentNotificationCenter()
		.getDeliveredNotificationsWithCompletionHandler(&finish);
}
