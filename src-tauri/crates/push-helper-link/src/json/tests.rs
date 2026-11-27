use serde_json::json;

use super::{canonical, unique_object};

fn text(value: serde_json::Value) -> String {
	String::from_utf8(canonical(&value)).unwrap()
}

#[test]
fn members_are_written_compact_in_sorted_order_at_every_depth() {
	assert_eq!(
		text(
			json!({"n": 1, "account": "a", "z": {"b": [true, null], "a": false}})
		),
		r#"{"account":"a","n":1,"z":{"a":false,"b":[true,null]}}"#
	);
	assert_eq!(text(json!({})), "{}");
	assert_eq!(text(json!([])), "[]");
}

#[test]
fn strings_escape_only_quotes_backslashes_and_control_bytes_like_the_helper() {
	assert_eq!(
		text(json!("a\"b\\c/d\u{7f}é🙂")),
		"\"a\\\"b\\\\c/d\u{7f}é🙂\""
	);
	assert_eq!(
		text(json!("\n\t\r\u{8}\u{c}\u{0}\u{1f}")),
		r#""\u000a\u0009\u000d\u0008\u000c\u0000\u001f""#
	);
	assert_eq!(text(json!({"\n": 1})), r#"{"\u000a":1}"#);
}

#[test]
fn integers_are_written_as_their_decimal_digits() {
	assert_eq!(
		text(json!([0, -7, i64::MAX, u64::MAX])),
		"[0,-7,9223372036854775807,18446744073709551615]"
	);
}

#[test]
fn a_unique_object_keeps_every_member_and_ignores_none() {
	let object = unique_object(br#"{"n":1,"extra":{"x":[1]}}"#).unwrap();
	assert_eq!(object.len(), 2);
	assert_eq!(object["extra"], json!({"x": [1]}));
}

#[test]
fn a_repeated_member_name_or_anything_but_an_object_is_refused() {
	for rejected in [
		&br#"{"n":1,"n":2}"#[..],
		br#"{"n":1,"account":"a","n":1}"#,
		br#"[1]"#,
		br#""text""#,
		br#"1"#,
		b"not json",
		b"",
		br#"{"n":1}x"#,
		b"{\"n\":\"\xff\"}",
	] {
		assert!(
			unique_object(rejected).is_none(),
			"{}",
			String::from_utf8_lossy(rejected)
		);
	}
}
