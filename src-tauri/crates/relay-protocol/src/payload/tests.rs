use std::collections::BTreeMap;

use super::{
	conversation_posted_id, decide, tap_posted_id, Decision, Notify, PushKind,
	PushText,
};

const NOW: i64 = 1_700_000_000_000;

type Data = BTreeMap<String, String>;

fn with(base: Data, extra: &[(&str, &str)]) -> Data {
	let mut data = base;
	for (key, value) in extra {
		data.insert((*key).to_owned(), (*value).to_owned());
	}
	data
}

fn without(base: Data, key: &str) -> Data {
	let mut data = base;
	data.remove(key);
	data
}

fn message(extra: &[(&str, &str)]) -> Data {
	let base = [
		("version", "2"),
		("notificationId", "n-1"),
		("channel", "id_grindr_notifications_channel_individual_v2"),
		("action", "grindr://conversation?id=111%3A222&senderId=111"),
		("title", "Viktor"),
		("body", "hey"),
		("senderId", "111"),
		("timestamp", "1699999999000"),
	];
	with(with(Data::new(), &base), extra)
}

fn tap(extra: &[(&str, &str)]) -> Data {
	let tap = message(&[
		("notificationId", "poll:tap:222"),
		("channel", "id_grindr_notifications_channel_tap_v2"),
		("action", "grindr://taps-inbox"),
		("body", "TAP_NOTIFICATION_BODY"),
		("translateBody", "true"),
		("senderId", "222"),
	]);
	with(tap, extra)
}

fn read_elsewhere(conversation_id: &str) -> Data {
	with(
		Data::new(),
		&[
			("version", "2"),
			("notificationId", &format!("poll:clear:{conversation_id}")),
			(
				"action",
				&format!("grindr://clear?conversationId={conversation_id}"),
			),
			("timestamp", "1699999999000"),
		],
	)
}

fn words(text: PushText) -> String {
	format!("[{text:?}]")
}

fn notify(data: &Data) -> Notify {
	match decide(data, NOW) {
		Decision::Notify(notify) => notify,
		other => panic!("expected a notification, got {other:?}"),
	}
}

fn title(data: &Data) -> String {
	notify(data).title.worded(words)
}

fn body(data: &Data) -> String {
	notify(data).body.worded(words)
}

#[test]
fn a_direct_message_becomes_a_notification_with_its_plaintext_title_and_body() {
	let decision = notify(&message(&[]));
	assert_eq!(decision.kind, PushKind::Message);
	assert_eq!(decision.title.clone().worded(words), "Viktor");
	assert_eq!(decision.body.clone().worded(words), "hey");
	assert_eq!(decision.dedupe_key, "n-1");
	assert_eq!(decision.group_key.as_deref(), Some("111:222"));
	assert_eq!(decision.sender_id.as_deref(), Some("111"));
	assert_eq!(decision.timestamp, 1699999999000);
}

#[test]
fn a_translated_body_is_worded_by_the_text_of_its_key_rather_than_shown_as_the_key(
) {
	let texts = [
		("CHAT_IMAGE_NOTIFICATION_BODY", PushText::Picture),
		("CHAT_LOCATION_NOTIFICATION_BODY", PushText::Location),
		("CHAT_GIF_NOTIFICATION_BODY", PushText::Gif),
		("CHAT_AUDIO_NOTIFICATION_BODY", PushText::Audio),
		("CHAT_GAYMOJI_NOTIFICATION_BODY", PushText::Gaymoji),
		(
			"CHAT_EXPIRING_IMAGE_NOTIFICATION_BODY",
			PushText::ExpiringImage,
		),
		("CHAT_VIDEO_NOTIFICATION_BODY", PushText::Video),
		("CHAT_ALBUM_NOTIFICATION_BODY", PushText::Album),
		(
			"CHAT_ALBUM_CONTENT_REACTION_NOTIFICATION_BODY",
			PushText::AlbumReaction,
		),
		("TAP_NOTIFICATION_BODY", PushText::Tap),
	];
	for (key, text) in texts {
		let data = message(&[("body", key), ("translateBody", "true")]);
		assert_eq!(body(&data), words(text), "{key}");
	}
}

#[test]
fn a_body_key_open_grind_does_not_know_falls_back_to_the_default_for_its_kind()
{
	let future = message(&[
		("body", "CHAT_FUTURE_NOTIFICATION_BODY"),
		("translateBody", "true"),
	]);
	assert_eq!(body(&future), "[Message]");
	let generic = message(&[
		("body", "CHAT_MESSAGE_NOTIFICATION_BODY"),
		("translateBody", "true"),
	]);
	assert_eq!(body(&generic), "[Message]");
	let future_tap = tap(&[("body", "FUTURE_TAP_NOTIFICATION_BODY")]);
	assert_eq!(body(&future_tap), "[Tap]");
}

#[test]
fn a_body_that_is_not_marked_for_translation_is_shown_as_sent() {
	let data = message(&[
		("body", "CHAT_IMAGE_NOTIFICATION_BODY"),
		("translateBody", "false"),
	]);
	assert_eq!(body(&data), "CHAT_IMAGE_NOTIFICATION_BODY");
}

#[test]
fn translate_flags_follow_parse_boolean_which_ignores_case_and_rejects_everything_else(
) {
	let untranslated =
		message(&[("body", "TAP_NOTIFICATION_BODY"), ("translateBody", "1")]);
	assert_eq!(body(&untranslated), "TAP_NOTIFICATION_BODY");
	let shouted = message(&[
		("body", "TAP_NOTIFICATION_BODY"),
		("translateBody", "TRUE"),
	]);
	assert_eq!(body(&shouted), "[Tap]");
}

#[test]
fn a_missing_or_empty_title_becomes_someone() {
	assert_eq!(title(&without(message(&[]), "title")), "[Someone]");
	assert_eq!(title(&message(&[("title", "")])), "[Someone]");
}

#[test]
fn a_translated_title_is_worded_as_someone_whether_its_key_is_known_or_not() {
	let known =
		message(&[("title", "SOMEONE_TITLE"), ("translateTitle", "true")]);
	assert_eq!(title(&known), "[Someone]");
	let unknown =
		message(&[("title", "FUTURE_TITLE"), ("translateTitle", "true")]);
	assert_eq!(title(&unknown), "[Someone]");
}

#[test]
fn a_title_that_is_not_marked_for_translation_is_shown_as_sent() {
	let data =
		message(&[("title", "SOMEONE_TITLE"), ("translateTitle", "false")]);
	assert_eq!(title(&data), "SOMEONE_TITLE");
}

#[test]
fn a_tap_is_recognised_by_its_channel_and_deeplink() {
	let data = message(&[
		("channel", "id_grindr_notifications_channel_tap_v2"),
		("action", "grindr://taps-inbox"),
		("body", "TAP_NOTIFICATION_BODY"),
		("translateBody", "true"),
	]);
	let decision = notify(&data);
	assert_eq!(decision.kind, PushKind::Tap);
	assert_eq!(decision.body.worded(words), "[Tap]");
	assert_eq!(decision.group_key, None);
}

#[test]
fn a_clear_push_withdraws_every_notification_from_the_named_senders() {
	assert_eq!(
		decide(
			&message(&[("action", "grindr://clear?profileIds=111,222")]),
			NOW
		),
		Decision::DismissSender {
			sender_ids: vec!["111".to_owned(), "222".to_owned()]
		}
	);
}

#[test]
fn a_clear_push_naming_a_tapper_still_withdraws_their_tap() {
	assert_eq!(
		decide(&tap(&[("action", "grindr://clear?profileIds=222")]), NOW),
		Decision::DismissSender {
			sender_ids: vec!["222".to_owned()]
		}
	);
}

#[test]
fn a_chat_read_elsewhere_withdraws_only_that_chat_never_the_peers_taps() {
	assert_eq!(
		decide(&read_elsewhere("111:222"), NOW),
		Decision::DismissConversation {
			conversation_id: "111:222".to_owned()
		}
	);
}

#[test]
fn a_chat_read_elsewhere_withdraws_the_very_notification_its_messages_were_posted_under(
) {
	let posted = notify(&message(&[]));
	let group_key = posted.group_key.clone().unwrap();
	let Decision::DismissConversation { conversation_id } =
		decide(&read_elsewhere(&group_key), NOW)
	else {
		panic!("not a conversation dismissal");
	};
	assert_eq!(posted.posted_id(), conversation_posted_id(&conversation_id));
}

#[test]
fn messages_share_one_notification_per_conversation_while_taps_stay_apart() {
	let first = notify(&message(&[]));
	let second = notify(&message(&[("notificationId", "n-2")]));
	assert_eq!(first.posted_id(), second.posted_id());
	let first_tap = notify(&tap(&[]));
	let second_tap = notify(&tap(&[("notificationId", "poll:tap:333")]));
	assert_ne!(first_tap.posted_id(), second_tap.posted_id());
}

#[test]
fn posted_ids_are_the_java_string_hash_codes_android_posts_under() {
	assert_eq!(conversation_posted_id(""), 0);
	assert_eq!(conversation_posted_id("111:222"), 1_987_865_865);
	assert_eq!(tap_posted_id("poll:tap:222"), -1_243_682_592);
	assert_eq!(conversation_posted_id("é😀"), 1_996_812);
}

#[test]
fn a_clear_push_naming_nobody_is_ignored() {
	assert_eq!(
		decide(&message(&[("action", "grindr://clear?profileIds=")]), NOW),
		Decision::Ignore
	);
}

#[test]
fn an_unsend_push_withdraws_the_one_notification_it_names() {
	assert_eq!(
		decide(
			&message(&[("action", "grindr://unsend?notificationId=n-9")]),
			NOW
		),
		Decision::DismissNotification {
			dedupe_key: "n-9".to_owned()
		}
	);
}

#[test]
fn an_unsend_naming_a_tap_withdraws_the_very_notification_the_tap_was_posted_under(
) {
	let posted = notify(&tap(&[]));
	let action =
		format!("grindr://unsend?notificationId={}", posted.dedupe_key);
	let Decision::DismissNotification { dedupe_key } =
		decide(&message(&[("action", &action)]), NOW)
	else {
		panic!("not a notification dismissal");
	};
	assert_eq!(posted.posted_id(), tap_posted_id(&dedupe_key));
}

#[test]
fn marketing_and_tracking_pushes_never_notify() {
	for extra in [
		("_ab", "true"),
		("af-uinstall-tracking", "1"),
		("campaignId", "summer-2026"),
		("pinpoint.campaign.campaign_id", "summer-2026"),
	] {
		assert_eq!(
			decide(&message(&[extra]), NOW),
			Decision::Ignore,
			"{extra:?}"
		);
	}
}

#[test]
fn a_direct_message_still_notifies_though_grindr_stamps_it_with_a_campaign_id()
{
	for key in ["campaignId", "pinpoint.campaign.campaign_id"] {
		assert_eq!(body(&message(&[(key, "_DIRECT")])), "hey");
	}
}

#[test]
fn the_payload_grindr_actually_sends_for_a_direct_message_is_rendered() {
	let live = with(
		Data::new(),
		&[
			("titleArgs", "[]"),
			(
				"action",
				"grindr://conversation?id=852120758:858049792&senderId=852120758",
			),
			("translateTitle", "false"),
			("imageUrl", "https://cdns.grindr.com/images/thumb/320x320/abc"),
			("body", "payload dump 215032"),
			("timestamp", "1789674633707"),
			("title", "Viktor"),
			("version", "2"),
			("pinpoint.campaign.campaign_id", "_DIRECT"),
			("translateBody", "false"),
			("channel", "id_grindr_notifications_channel_individual_v2"),
			("notificationId", "4f7ebba2-1cc9-421a-9495-7263a38f0437"),
			("senderId", "852120758"),
			("bodyArgs", "[]"),
		],
	);
	let decision = notify(&live);
	assert_eq!(decision.kind, PushKind::Message);
	assert_eq!(decision.title.clone().worded(words), "Viktor");
	assert_eq!(decision.body.clone().worded(words), "payload dump 215032");
	assert_eq!(decision.dedupe_key, "4f7ebba2-1cc9-421a-9495-7263a38f0437");
	assert_eq!(decision.group_key.as_deref(), Some("852120758:858049792"));
	assert_eq!(decision.sender_id.as_deref(), Some("852120758"));
	assert_eq!(decision.timestamp, 1789674633707);
}

#[test]
fn push_types_open_grind_does_not_render_yet_are_ignored() {
	let data = message(&[
		("channel", "id_grindr_notifications_channel_fresh_albums"),
		("action", "grindr://fresh-albums?albumIds=1"),
	]);
	assert_eq!(decide(&data, NOW), Decision::Ignore);
}

#[test]
fn payloads_that_are_not_version_two_are_ignored() {
	assert_eq!(decide(&message(&[("version", "1")]), NOW), Decision::Ignore);
	assert_eq!(
		decide(&without(message(&[]), "version"), NOW),
		Decision::Ignore
	);
}

#[test]
fn an_action_outside_the_grindr_scheme_is_ignored() {
	let foreign = message(&[("action", "https://evil.example/pwn")]);
	assert_eq!(decide(&foreign, NOW), Decision::Ignore);
	assert_eq!(
		decide(&without(message(&[]), "action"), NOW),
		Decision::Ignore
	);
}

#[test]
fn a_payload_with_no_body_or_no_notification_id_is_ignored() {
	assert_eq!(
		decide(&without(message(&[]), "body"), NOW),
		Decision::Ignore
	);
	assert_eq!(decide(&message(&[("body", "")]), NOW), Decision::Ignore);
	assert_eq!(
		decide(&without(message(&[]), "notificationId"), NOW),
		Decision::Ignore
	);
}

#[test]
fn a_timestamp_that_is_missing_or_unparseable_falls_back_to_now() {
	assert_eq!(notify(&without(message(&[]), "timestamp")).timestamp, NOW);
	assert_eq!(notify(&message(&[("timestamp", "soon")])).timestamp, NOW);
}

#[test]
fn a_push_we_cannot_route_is_ignored_even_when_it_arrives_on_a_channel_we_render(
) {
	let data = message(&[
		("action", "grindr://favorite-profile?profileID=852120758"),
		("channel", "id_grindr_notifications_channel_individual_v2"),
		("body", "Viktor is online"),
	]);
	assert_eq!(decide(&data, NOW), Decision::Ignore);
}

#[test]
fn the_scheme_matches_in_any_case_as_kotlin_ignore_case_does() {
	for action in [
		"GRINDR://conversation?id=1:2",
		"Grindr://Conversation/?id=1:2",
		"grındr://x?id=1:2",
		"grİndr://x?id=1:2",
	] {
		assert_eq!(
			notify(&message(&[("action", action)])).kind,
			PushKind::Message
		);
	}
	for action in ["grindr:/conversation", "grindr", "ｇrindr://conversation"]
	{
		assert_eq!(
			decide(&message(&[("action", action)]), NOW),
			Decision::Ignore
		);
	}
}

#[test]
fn query_values_decode_as_java_url_decoder_does_and_stay_raw_when_malformed() {
	let group_key = |query: &str| {
		let action = format!("grindr://conversation?{query}");
		notify(&message(&[("action", &action)])).group_key
	};
	assert_eq!(group_key("id=a+b%20c%C3%A9"), Some("a b cé".to_owned()));
	assert_eq!(group_key("id=%ff%41"), Some("\u{fffd}A".to_owned()));
	assert_eq!(group_key("id=%+41"), Some("\u{4}1".to_owned()));
	assert_eq!(group_key("id=%-0x"), Some("\u{0}x".to_owned()));
	for malformed in ["%", "%4", "a%4", "%zz", "%-1", "%41%4", "%é1"] {
		assert_eq!(
			group_key(&format!("id={malformed}")),
			Some(malformed.to_owned()),
			"{malformed}"
		);
	}
	assert_eq!(group_key("id="), None);
	assert_eq!(group_key("id"), None);
	assert_eq!(group_key("other=1&id=2&id=3"), Some("2".to_owned()));
}

#[test]
fn clear_sender_ids_are_trimmed_of_kotlin_whitespace_and_blank_ones_dropped() {
	let action = "grindr://clear?profileIds=%20111%09,%1C,,\u{3000}222";
	assert_eq!(
		decide(&message(&[("action", action)]), NOW),
		Decision::DismissSender {
			sender_ids: vec!["111".to_owned(), "222".to_owned()]
		}
	);
}

#[test]
fn a_blank_sender_id_is_dropped() {
	for blank in ["", " ", "\u{a0}\u{1f}"] {
		assert_eq!(notify(&message(&[("senderId", blank)])).sender_id, None);
	}
	assert_eq!(
		notify(&message(&[("senderId", "\u{85}")]))
			.sender_id
			.as_deref(),
		Some("\u{85}")
	);
}

#[test]
fn every_kind_has_a_category_that_round_trips() {
	for kind in [PushKind::Message, PushKind::Tap] {
		assert_eq!(PushKind::of_category(kind.category()), Some(kind));
	}
}

#[test]
fn category_names_are_stable_because_they_key_a_stored_preference() {
	assert_eq!(PushKind::Message.category(), "messages");
	assert_eq!(PushKind::Tap.category(), "taps");
}

#[test]
fn an_unknown_category_is_not_a_kind() {
	assert_eq!(PushKind::of_category("albums"), None);
}
