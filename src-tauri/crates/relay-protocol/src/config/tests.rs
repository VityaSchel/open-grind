use serde_json::{Map, Value};

use super::{config_json, endpoint_digest, json_object, json_string};

const ENDPOINT: &str = "https://push.example.net/wpush/v2/abc123";
const P256DH: &str = concat!(
	"BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-",
	"AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
);
const AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";
const VAPID: &str = "iAzcyW-1VPVkQ76lLNwI0M0RzSiVktuXmy2n0nMVNEk";

fn parsed(json: &str) -> Map<String, Value> {
	serde_json::from_str(json).unwrap()
}

fn config(url: &str) -> String {
	config_json(url, P256DH, AUTH, Some(VAPID))
}

fn expected_config(escaped_endpoint: &str) -> String {
	format!(
		r#"{{"endpoint":"{escaped_endpoint}","keys":{{"p256dh":"{P256DH}","auth":"{AUTH}"}},"vapid":"{VAPID}"}}"#
	)
}

fn keys_of(map: &Map<String, Value>) -> Vec<&str> {
	map.keys().map(String::as_str).collect()
}

#[test]
fn the_config_has_exactly_the_endpoint_the_keys_and_the_vapid_fields() {
	let config = parsed(&config(ENDPOINT));
	let mut fields = keys_of(&config);
	fields.sort_unstable();
	assert_eq!(fields, ["endpoint", "keys", "vapid"]);
	assert_eq!(config["endpoint"], ENDPOINT);
	assert_eq!(config["vapid"], VAPID);
	let keys = config["keys"].as_object().unwrap();
	let mut key_fields = keys_of(keys);
	key_fields.sort_unstable();
	assert_eq!(key_fields, ["auth", "p256dh"]);
	assert_eq!(keys["p256dh"], P256DH);
	assert_eq!(keys["auth"], AUTH);
}

#[test]
fn without_a_vapid_key_the_config_holds_only_the_endpoint_and_the_keys() {
	assert_eq!(
		config_json(ENDPOINT, P256DH, AUTH, None),
		format!(
			r#"{{"endpoint":"{ENDPOINT}","keys":{{"p256dh":"{P256DH}","auth":"{AUTH}"}}}}"#
		)
	);
}

#[test]
fn the_config_bytes_keep_the_endpoint_verbatim_slashes_query_and_plain_http_included(
) {
	for url in [
		ENDPOINT,
		"https://ntfy.example.net/upAbC?up=1",
		"http://192.168.1.2:8080/UP?x=a%2Fb&y=1",
	] {
		assert_eq!(config(url), expected_config(url));
	}
}

#[test]
fn a_quote_and_a_backslash_in_the_endpoint_are_the_only_characters_escaped() {
	let url = "https://ntfy.example.net/up\"Ab\\C?up=1";
	let escaped = r#"https://ntfy.example.net/up\"Ab\\C?up=1"#;
	assert_eq!(config(url), expected_config(escaped));
	assert_eq!(parsed(&config(url))["endpoint"], url);
}

#[test]
fn non_ascii_endpoint_characters_are_written_as_utf8_bytes_not_escapes() {
	let url = "https://push.example.net/café/\u{2028}";
	assert_eq!(config(url).as_bytes(), expected_config(url).as_bytes());
	assert_eq!(parsed(&config(url))["endpoint"], url);
}

#[test]
fn the_config_is_compact_utf8_without_a_byte_order_mark() {
	let config = config("https://push.example.net/é");
	assert_eq!(config.as_bytes().first(), Some(&b'{'));
	assert_eq!(config.as_bytes().last(), Some(&b'}'));
	assert!(!config.contains('\n'));
	assert!(!config.contains(' '));
	assert!(config.contains('é'));
}

#[test]
fn a_quote_and_a_backslash_are_escaped_with_a_backslash() {
	assert_eq!(json_string("a\"b\\c"), r#""a\"b\\c""#);
}

#[test]
fn control_characters_are_written_as_four_digit_lowercase_unicode_escapes() {
	assert_eq!(json_string("\u{0}\u{a}\u{1f}"), r#""\u0000\u000a\u001f""#);
}

#[test]
fn slashes_del_and_non_ascii_characters_are_written_as_they_are_in_utf8() {
	let value = "a/b\u{7f}é\u{2028}\u{1f600}";
	assert_eq!(json_string(value), format!("\"{value}\""));
}

#[test]
fn an_object_joins_its_members_in_order_without_whitespace() {
	let json =
		json_object(&[("b", json_string("1")), ("a", String::from("{}"))]);
	assert_eq!(json, r#"{"b":"1","a":{}}"#);
}

#[test]
fn every_escaped_string_parses_back_to_the_original() {
	let value: String = (0u8..0x80)
		.map(char::from)
		.chain(['é', '\u{2028}'])
		.collect();
	let parsed = parsed(&json_object(&[("value", json_string(&value))]));
	assert_eq!(parsed["value"], value.as_str());
}

#[test]
fn the_digest_is_the_hex_sha256_of_the_url_the_p256dh_and_the_auth_joined_by_nul_bytes(
) {
	assert_eq!(
		endpoint_digest(ENDPOINT, P256DH, AUTH),
		"b10cef8a1cbc399f15838458caacb76f049a4e8cc9f5fc8adae92ff5beb8f96b"
	);
	assert_eq!(
		endpoint_digest("https://ntfy.example.net/upAbC?up=1", "p", "a"),
		"0b7d21f268a086fb71f1b3afdb12cffcb5d8498d61f2e0f2adff675de4a63a31"
	);
}

#[test]
fn moving_a_character_across_a_separator_changes_the_digest() {
	assert_ne!(
		endpoint_digest("ab", "c", "d"),
		endpoint_digest("a", "bc", "d")
	);
	assert_ne!(
		endpoint_digest("a", "bc", "d"),
		endpoint_digest("a", "b", "cd")
	);
}

#[test]
fn a_changed_url_p256dh_or_auth_changes_the_digest() {
	let digest = endpoint_digest(ENDPOINT, P256DH, AUTH);
	let changed_p256dh = P256DH.replacen('B', "C", 1);
	let changed_auth = AUTH.replacen('B', "C", 1);
	assert_ne!(
		digest,
		endpoint_digest(&format!("{ENDPOINT}?up=1"), P256DH, AUTH)
	);
	assert_ne!(digest, endpoint_digest(ENDPOINT, &changed_p256dh, AUTH));
	assert_ne!(digest, endpoint_digest(ENDPOINT, P256DH, &changed_auth));
}
