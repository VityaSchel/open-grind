use std::sync::{Mutex, MutexGuard, PoisonError};

use relay_protocol::{deeplink_target, query_parameter};
use tauri::ipc::Channel;

use super::PushSignal;

const CHAT_THREAD_PREFIX: &str = "chat:";
const TAPS_THREAD: &str = "taps";
const CONVERSATION_DEEPLINK: &str = "grindr://conversation";
const TAPS_DEEPLINK: &str = "grindr://taps-inbox";
const PROFILE_SEPARATOR: char = ':';
const HELPER_TAP_PREFIX: &str = "opengrind://push?action=";
const MAXIMUM_LINK_LENGTH: usize = 1024;

static DEEPLINK: Mutex<Option<String>> = Mutex::new(None);
static WATCHER: Mutex<Option<Channel<PushSignal>>> = Mutex::new(None);

pub(super) struct Tapped<'a> {
	pub(super) thread: &'a str,
	pub(super) signed_in_profile: Option<&'a str>,
}

pub(super) struct Linked<'a> {
	pub(super) url: &'a str,
	pub(super) signed_in_profile: Option<&'a str>,
}

struct Conversation<'a> {
	id: &'a str,
	signed_in_profile: Option<&'a str>,
}

pub(super) fn tapped_deeplink(tapped: Tapped<'_>) -> Option<String> {
	if tapped.thread == TAPS_THREAD {
		return Some(TAPS_DEEPLINK.to_owned());
	}
	own_conversation(Conversation {
		id: tapped.thread.strip_prefix(CHAT_THREAD_PREFIX)?,
		signed_in_profile: tapped.signed_in_profile,
	})
}

pub(super) fn linked_deeplink(linked: Linked<'_>) -> Option<String> {
	if linked.url.len() > MAXIMUM_LINK_LENGTH {
		return None;
	}
	let encoded = linked.url.strip_prefix(HELPER_TAP_PREFIX)?;
	if !encoded.bytes().all(is_url_encoded) {
		return None;
	}
	let action = query_parameter(linked.url, "action")?;
	match deeplink_target(&action).as_str() {
		TAPS_DEEPLINK => Some(TAPS_DEEPLINK.to_owned()),
		CONVERSATION_DEEPLINK => own_conversation(Conversation {
			id: &query_parameter(&action, "id")?,
			signed_in_profile: linked.signed_in_profile,
		}),
		_ => None,
	}
}

fn own_conversation(conversation: Conversation<'_>) -> Option<String> {
	let profile_id = conversation.signed_in_profile?;
	let (first, second) = conversation.id.split_once(PROFILE_SEPARATOR)?;
	let members = [first, second];
	let well_formed = members.iter().all(|member| {
		!member.is_empty() && member.bytes().all(|byte| byte.is_ascii_digit())
	});
	(well_formed && members.contains(&profile_id))
		.then(|| format!("{CONVERSATION_DEEPLINK}?id={}", conversation.id))
}

fn is_url_encoded(byte: u8) -> bool {
	byte.is_ascii_alphanumeric() || b"-._~%".contains(&byte)
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
	mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn leave(deeplink: String) {
	*locked(&DEEPLINK) = Some(deeplink);
	if let Some(watcher) = locked(&WATCHER).as_ref() {
		watcher
			.send(PushSignal {
				deeplink_pending: true,
				token_changed: false,
				setup_stage: None,
			})
			.ok();
	}
}

pub(super) fn take_deeplink() -> Option<String> {
	locked(&DEEPLINK).take()
}

pub(super) fn deeplink_pending() -> bool {
	locked(&DEEPLINK).is_some()
}

pub(super) fn watch(on_event: Channel<PushSignal>) {
	*locked(&WATCHER) = Some(on_event);
}

#[cfg(test)]
mod tests {
	use std::sync::Arc;

	use super::*;

	const CONVERSATION_TAP: &str = "opengrind://push?action=grindr%3A%2F%2Fconversation%3Fid%3D111%253A222%26senderId%3D111";
	const TAPS_TAP: &str = "opengrind://push?action=grindr%3A%2F%2Ftaps-inbox";

	fn tapped(thread: &str) -> Option<String> {
		tapped_deeplink(Tapped {
			thread,
			signed_in_profile: Some("222"),
		})
	}

	fn linked(url: &str) -> Option<String> {
		linked_deeplink(Linked {
			url,
			signed_in_profile: Some("222"),
		})
	}

	fn linked_action(action: &str) -> Option<String> {
		let encoded: String =
			action.bytes().map(|byte| format!("%{byte:02X}")).collect();
		linked(&format!("{HELPER_TAP_PREFIX}{encoded}"))
	}

	#[test]
	fn a_conversation_of_the_signed_in_profile_opens_its_chat() {
		assert_eq!(
			tapped("chat:111:222").as_deref(),
			Some("grindr://conversation?id=111:222")
		);
		assert_eq!(
			tapped("chat:222:333").as_deref(),
			Some("grindr://conversation?id=222:333")
		);
	}

	#[test]
	fn a_conversation_of_another_profile_or_while_signed_out_opens_nothing() {
		assert_eq!(tapped("chat:111:333"), None);
		assert_eq!(tapped("chat:1222:333"), None);
		assert_eq!(
			tapped_deeplink(Tapped {
				thread: "chat:111:222",
				signed_in_profile: None,
			}),
			None
		);
	}

	#[test]
	fn taps_open_the_taps_inbox_for_whoever_is_signed_in() {
		assert_eq!(tapped("taps").as_deref(), Some("grindr://taps-inbox"));
		assert_eq!(
			tapped_deeplink(Tapped {
				thread: "taps",
				signed_in_profile: None,
			})
			.as_deref(),
			Some("grindr://taps-inbox")
		);
	}

	#[test]
	fn any_other_thread_opens_nothing() {
		for thread in [
			"",
			"og.housekeeping",
			"chat:",
			"chat:222",
			"chat:222:",
			"chat:111:222:333",
			"chat:222:abc",
			"chat:222:333?x=1",
			"chat:222:333&id=444",
			"Taps",
		] {
			assert_eq!(tapped(thread), None, "{thread}");
		}
	}

	#[test]
	fn a_link_from_the_helper_opens_what_the_tapped_notification_names() {
		assert_eq!(linked(CONVERSATION_TAP), tapped("chat:111:222"));
		assert_eq!(
			linked(CONVERSATION_TAP).as_deref(),
			Some("grindr://conversation?id=111:222")
		);
		assert_eq!(linked(TAPS_TAP).as_deref(), Some("grindr://taps-inbox"));
	}

	#[test]
	fn a_link_names_its_target_as_loosely_as_the_notification_did() {
		for action in [
			"grindr://conversation?id=111:222",
			"grindr://Conversation/?senderId=111&id=111%3a222",
		] {
			assert_eq!(
				linked_action(action).as_deref(),
				Some("grindr://conversation?id=111:222"),
				"{action}"
			);
		}
		assert_eq!(
			linked_action("grindr://taps-inbox/?senderId=1").as_deref(),
			Some("grindr://taps-inbox")
		);
	}

	#[test]
	fn a_link_to_another_profiles_chat_or_while_signed_out_opens_nothing() {
		for action in [
			"grindr://conversation?id=111:333",
			"grindr://conversation?id=1222:333",
			"grindr://conversation?id=111:333&id=111:222",
			"grindr://conversation?id=111:333&senderId=222",
		] {
			assert_eq!(linked_action(action), None, "{action}");
		}
		assert_eq!(
			linked_deeplink(Linked {
				url: CONVERSATION_TAP,
				signed_in_profile: None,
			}),
			None
		);
	}

	#[test]
	fn a_link_to_anything_but_a_chat_or_the_taps_inbox_opens_nothing() {
		for action in [
			"",
			"grindr://conversation",
			"grindr://conversation?id=",
			"grindr://conversation?id=222",
			"grindr://conversation?id=222:",
			"grindr://conversation?id=111:222:333",
			"grindr://conversation?id=111:222/../../settings",
			"grindr://conversation?id=111:222%26x=1",
			"grindr://conversation?id= 111:222",
			"grindr://conversation?id=111:222\0",
			"grindr://conversation?id=\u{661}:222",
			"grindr://conversation/111:222",
			"grindr://conversation.evil?id=111:222",
			"grindr://user@conversation?id=111:222",
			"grindr://clear?conversationId=111:222",
			"grindr://taps-inbox2",
			"opengrind://push-helper?v=1&m=AAAA",
			"https://conversation?id=111:222",
			"javascript:alert(1)",
		] {
			assert_eq!(linked_action(action), None, "{action}");
		}
	}

	#[test]
	fn a_link_not_shaped_like_the_helpers_opens_nothing() {
		for url in [
			"",
			"opengrind://push",
			"opengrind://push?",
			"opengrind://push?action=",
			"opengrind://push?action=%",
			"opengrind://push?action=%FF%FE",
			"opengrind://push?route=grindr%3A%2F%2Ftaps-inbox",
			"opengrind://push?x=1&action=grindr%3A%2F%2Ftaps-inbox",
			"opengrind://push?action=grindr%3A%2F%2Ftaps-inbox&x=1",
			"opengrind://push?action=grindr%3A%2F%2Ftaps-inbox?x=1",
			"opengrind://push?action=grindr%3A%2F%2Ftaps-inbox%3F#x",
			"opengrind://push?action=grindr://taps-inbox",
			"opengrind://push/?action=grindr%3A%2F%2Ftaps-inbox",
			"opengrind://user@push?action=grindr%3A%2F%2Ftaps-inbox",
			"opengrind://push:1?action=grindr%3A%2F%2Ftaps-inbox",
			"opengrind://push-helper?action=grindr%3A%2F%2Ftaps-inbox",
			"opengrind://pushes?action=grindr%3A%2F%2Ftaps-inbox",
			"opengrind-notifications://push?action=grindr%3A%2F%2Ftaps-inbox",
			"https://push?action=grindr%3A%2F%2Ftaps-inbox",
			" opengrind://push?action=grindr%3A%2F%2Ftaps-inbox",
		] {
			assert_eq!(linked(url), None, "{url}");
		}
	}

	#[test]
	fn a_link_is_followed_only_up_to_its_longest_length() {
		let padded = |length: usize| format!("{TAPS_TAP}%3F{:x<length$}", "");
		let room = MAXIMUM_LINK_LENGTH - padded(0).len();
		assert_eq!(
			linked(&padded(room)).as_deref(),
			Some("grindr://taps-inbox")
		);
		assert_eq!(linked(&padded(room + 1)), None);
	}

	#[test]
	fn a_followed_tap_tells_the_page_and_waits_for_it_once() {
		leave("grindr://conversation?id=111:222".to_owned());
		assert!(deeplink_pending());
		let signals = Arc::new(Mutex::new(Vec::new()));
		let seen = signals.clone();
		watch(Channel::new(move |signal| {
			locked(&seen).push(signal.deserialize::<serde_json::Value>()?);
			Ok(())
		}));

		leave("grindr://taps-inbox".to_owned());

		assert_eq!(
			*locked(&signals),
			[serde_json::json!({
				"deeplinkPending": true,
				"tokenChanged": false,
				"setupStage": null,
			})]
		);
		assert_eq!(take_deeplink().as_deref(), Some("grindr://taps-inbox"));
		assert!(!deeplink_pending());
		assert_eq!(take_deeplink(), None);
	}
}
