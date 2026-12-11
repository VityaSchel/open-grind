use std::collections::BTreeMap;

const VERSION_2: &str = "2";
const DEEPLINK_PREFIX: &str = "grindr://";
const CLEAR_DEEPLINK: &str = "grindr://clear";
const UNSEND_DEEPLINK: &str = "grindr://unsend";
const CONVERSATION_DEEPLINK: &str = "grindr://conversation";
const TAPS_DEEPLINK: &str = "grindr://taps-inbox";
const FAVORITE_DEEPLINK: &str = "grindr://favorite-profile";
const CHATS_CHANNEL: &str = "id_grindr_notifications_channel_individual_v2";
const TAPS_CHANNEL: &str = "id_grindr_notifications_channel_tap_v2";
const DIRECT_CAMPAIGN: &str = "_DIRECT";
const TRACKING_KEYS: [&str; 2] = ["_ab", "af-uinstall-tracking"];
const CAMPAIGN_KEYS: [&str; 2] =
	["campaignId", "pinpoint.campaign.campaign_id"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PushKind {
	Message,
	Tap,
}

impl PushKind {
	pub fn category(self) -> &'static str {
		match self {
			PushKind::Message => "messages",
			PushKind::Tap => "taps",
		}
	}

	pub fn of_category(wire: &str) -> Option<PushKind> {
		[PushKind::Message, PushKind::Tap]
			.into_iter()
			.find(|kind| kind.category() == wire)
	}

	fn default_body(self) -> PushText {
		match self {
			PushKind::Message => PushText::Message,
			PushKind::Tap => PushText::Tap,
		}
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PushText {
	Someone,
	Message,
	Picture,
	ExpiringImage,
	Album,
	AlbumReaction,
	Audio,
	Video,
	Gaymoji,
	Gif,
	Location,
	Tap,
}

impl PushText {
	fn of_grindr_key(key: &str) -> Option<PushText> {
		Some(match key {
			"SOMEONE_TITLE" => PushText::Someone,
			"TAP_NOTIFICATION_BODY" => PushText::Tap,
			"CHAT_IMAGE_NOTIFICATION_BODY" => PushText::Picture,
			"CHAT_LOCATION_NOTIFICATION_BODY" => PushText::Location,
			"CHAT_GIF_NOTIFICATION_BODY" => PushText::Gif,
			"CHAT_AUDIO_NOTIFICATION_BODY" => PushText::Audio,
			"CHAT_GAYMOJI_NOTIFICATION_BODY" => PushText::Gaymoji,
			"CHAT_EXPIRING_IMAGE_NOTIFICATION_BODY" => PushText::ExpiringImage,
			"CHAT_VIDEO_NOTIFICATION_BODY" => PushText::Video,
			"CHAT_ALBUM_NOTIFICATION_BODY" => PushText::Album,
			"CHAT_ALBUM_CONTENT_REACTION_NOTIFICATION_BODY" => {
				PushText::AlbumReaction
			}
			_ => return None,
		})
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wording {
	Sent(String),
	Localized(PushText),
}

impl Wording {
	pub fn worded(self, words: impl FnOnce(PushText) -> String) -> String {
		match self {
			Wording::Sent(text) => text,
			Wording::Localized(text) => words(text),
		}
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notify {
	pub kind: PushKind,
	pub dedupe_key: String,
	pub group_key: Option<String>,
	pub title: Wording,
	pub body: Wording,
	pub deeplink: String,
	pub sender_id: Option<String>,
	pub timestamp: i64,
}

impl Notify {
	pub fn posted_id(&self) -> i32 {
		match self.kind {
			PushKind::Message => {
				java_hash(self.group_key.as_deref().unwrap_or(&self.dedupe_key))
			}
			PushKind::Tap => tap_posted_id(&self.dedupe_key),
		}
	}
}

pub fn conversation_posted_id(conversation_id: &str) -> i32 {
	java_hash(conversation_id)
}

pub fn tap_posted_id(dedupe_key: &str) -> i32 {
	java_hash(dedupe_key)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
	Notify(Notify),
	DismissSender { sender_ids: Vec<String> },
	DismissConversation { conversation_id: String },
	DismissNotification { dedupe_key: String },
	Ignore,
}

pub fn decide(data: &BTreeMap<String, String>, fallback_ts: i64) -> Decision {
	let field = |key: &str| data.get(key).map(String::as_str);
	if is_campaign(data) || field("version") != Some(VERSION_2) {
		return Decision::Ignore;
	}

	let action = field("action").unwrap_or_default();
	if !has_deeplink_prefix(action) {
		return Decision::Ignore;
	}
	let target = deeplink_target(action);

	if target == CLEAR_DEEPLINK {
		return match query_parameter(action, "conversationId") {
			Some(conversation_id) => {
				Decision::DismissConversation { conversation_id }
			}
			None => dismiss_sender(action),
		};
	}
	if target == UNSEND_DEEPLINK {
		return match query_parameter(action, "notificationId") {
			Some(dedupe_key) => Decision::DismissNotification { dedupe_key },
			None => Decision::Ignore,
		};
	}

	let Some(kind) = kind_of(&target, field("channel")) else {
		return Decision::Ignore;
	};
	let notification_id = field("notificationId").unwrap_or_default();
	let body =
		resolve(field("body"), field("translateBody"), kind.default_body());
	let Some(body) = body.filter(|_| !notification_id.is_empty()) else {
		return Decision::Ignore;
	};

	Decision::Notify(Notify {
		kind,
		dedupe_key: notification_id.to_owned(),
		group_key: query_parameter(action, "id"),
		title: resolve(
			field("title"),
			field("translateTitle"),
			PushText::Someone,
		)
		.unwrap_or(Wording::Localized(PushText::Someone)),
		body,
		deeplink: action.to_owned(),
		sender_id: field("senderId")
			.filter(|sender_id| !is_blank(sender_id))
			.map(str::to_owned),
		timestamp: field("timestamp")
			.and_then(|timestamp| timestamp.parse().ok())
			.unwrap_or(fallback_ts),
	})
}

fn is_campaign(data: &BTreeMap<String, String>) -> bool {
	TRACKING_KEYS.iter().any(|key| data.contains_key(*key))
		|| CAMPAIGN_KEYS.iter().any(|key| {
			data.get(*key)
				.is_some_and(|campaign| campaign != DIRECT_CAMPAIGN)
		})
}

fn has_deeplink_prefix(action: &str) -> bool {
	let mut characters = action.chars();
	DEEPLINK_PREFIX.chars().all(|expected| {
		characters
			.next()
			.is_some_and(|actual| equals_ignoring_case(actual, expected))
	})
}

fn equals_ignoring_case(actual: char, expected: char) -> bool {
	actual.eq_ignore_ascii_case(&expected)
		|| (expected == 'i' && matches!(actual, '\u{130}' | '\u{131}'))
}

fn kind_of(target: &str, channel: Option<&str>) -> Option<PushKind> {
	match target {
		CONVERSATION_DEEPLINK => Some(PushKind::Message),
		TAPS_DEEPLINK => Some(PushKind::Tap),
		FAVORITE_DEEPLINK => None,
		_ => match channel {
			Some(CHATS_CHANNEL) => Some(PushKind::Message),
			Some(TAPS_CHANNEL) => Some(PushKind::Tap),
			_ => None,
		},
	}
}

fn resolve(
	value: Option<&str>,
	translate: Option<&str>,
	fallback: PushText,
) -> Option<Wording> {
	let value = value.filter(|value| !value.is_empty())?;
	if !translate.is_some_and(|flag| flag.eq_ignore_ascii_case("true")) {
		return Some(Wording::Sent(value.to_owned()));
	}
	Some(Wording::Localized(
		PushText::of_grindr_key(value).unwrap_or(fallback),
	))
}

fn dismiss_sender(action: &str) -> Decision {
	let sender_ids: Vec<String> = query_parameter(action, "profileIds")
		.unwrap_or_default()
		.split(',')
		.map(trim_whitespace)
		.filter(|sender_id| !sender_id.is_empty())
		.map(str::to_owned)
		.collect();
	if sender_ids.is_empty() {
		Decision::Ignore
	} else {
		Decision::DismissSender { sender_ids }
	}
}

fn before(text: &str, delimiter: char) -> &str {
	text.split_once(delimiter).map_or(text, |(head, _)| head)
}

fn after(text: &str, delimiter: char) -> &str {
	text.split_once(delimiter).map_or("", |(_, tail)| tail)
}

pub fn deeplink_target(action: &str) -> String {
	before(action, '?').trim_end_matches('/').to_lowercase()
}

pub fn query_parameter(action: &str, name: &str) -> Option<String> {
	let pair = after(action, '?')
		.split('&')
		.find(|pair| before(pair, '=') == name)?;
	let raw = after(pair, '=');
	let decoded = url_decode(raw).unwrap_or_else(|| raw.to_owned());
	Some(decoded).filter(|value| !value.is_empty())
}

fn url_decode(value: &str) -> Option<String> {
	let bytes = value.as_bytes();
	let mut out = Vec::with_capacity(bytes.len());
	let mut index = 0;
	while index < bytes.len() {
		match bytes[index] {
			b'+' => {
				out.push(b' ');
				index += 1;
			}
			b'%' => {
				let mut escaped = Vec::new();
				while bytes.get(index) == Some(&b'%') {
					let pair = bytes.get(index + 1..index + 3)?;
					escaped.push(escaped_byte(pair[0], pair[1])?);
					index += 3;
				}
				out.extend_from_slice(
					String::from_utf8_lossy(&escaped).as_bytes(),
				);
			}
			byte => {
				out.push(byte);
				index += 1;
			}
		}
	}
	String::from_utf8(out).ok()
}

fn escaped_byte(first: u8, second: u8) -> Option<u8> {
	let low = char::from(second).to_digit(16)?;
	let value = match first {
		b'+' => low,
		b'-' if low == 0 => 0,
		b'-' => return None,
		_ => char::from(first).to_digit(16)? << 4 | low,
	};
	u8::try_from(value).ok()
}

fn is_kotlin_whitespace(character: char) -> bool {
	(character.is_whitespace() && character != '\u{85}')
		|| ('\u{1c}'..='\u{1f}').contains(&character)
}

fn trim_whitespace(text: &str) -> &str {
	text.trim_matches(is_kotlin_whitespace)
}

fn is_blank(text: &str) -> bool {
	text.chars().all(is_kotlin_whitespace)
}

fn java_hash(text: &str) -> i32 {
	text.encode_utf16().fold(0i32, |hash, unit| {
		hash.wrapping_mul(31).wrapping_add(i32::from(unit))
	})
}

#[cfg(test)]
mod tests;
