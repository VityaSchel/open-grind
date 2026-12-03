const CHAT_THREAD_PREFIX: &str = "chat:";
const TAPS_THREAD: &str = "taps";
const CONVERSATION_DEEPLINK: &str = "grindr://conversation";
const TAPS_DEEPLINK: &str = "grindr://taps-inbox";
const PROFILE_SEPARATOR: char = ':';

pub(super) struct Tapped<'a> {
	pub(super) thread: &'a str,
	pub(super) signed_in_profile: Option<&'a str>,
}

pub(super) fn deeplink(tapped: Tapped<'_>) -> Option<String> {
	if tapped.thread == TAPS_THREAD {
		return Some(TAPS_DEEPLINK.to_owned());
	}
	let conversation_id = tapped.thread.strip_prefix(CHAT_THREAD_PREFIX)?;
	let profile_id = tapped.signed_in_profile?;
	let well_formed = conversation_id.split(PROFILE_SEPARATOR).all(|part| {
		!part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())
	});
	let own = conversation_id
		.split(PROFILE_SEPARATOR)
		.any(|part| part == profile_id);
	(well_formed && own)
		.then(|| format!("{CONVERSATION_DEEPLINK}?id={conversation_id}"))
}

#[cfg(test)]
mod tests {
	use super::*;

	fn tapped(thread: &str) -> Option<String> {
		deeplink(Tapped {
			thread,
			signed_in_profile: Some("222"),
		})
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
			deeplink(Tapped {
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
			deeplink(Tapped {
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
			"chat:222:",
			"chat:222:abc",
			"chat:222:333?x=1",
			"chat:222:333&id=444",
			"Taps",
		] {
			assert_eq!(tapped(thread), None, "{thread}");
		}
	}
}
