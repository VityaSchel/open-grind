use serde_json::{json, Value};

use super::{NotificationTemplate, MAXIMUM_TEMPLATE_SIZE};
use crate::error::TemplateFault;
use crate::json::canonical;
use crate::test_support::small_template;

fn padded(size: usize) -> Value {
	let base = json!({"v": 1, "rev": 0, "strings": {"fallback": ""}});
	let padding = size - canonical(&base).len();
	json!({"v": 1, "rev": 0, "strings": {"fallback": "x".repeat(padding)}})
}

#[test]
fn a_template_keeps_its_source_and_revision() {
	let template = small_template();
	assert_eq!(template.revision(), 3);
	assert_eq!(template.source()["lang"], json!("de"));
	assert_eq!(
		NotificationTemplate::from_json(&canonical(template.source())),
		Ok(template)
	);
}

#[test]
fn a_template_needs_version_1_and_a_revision_that_is_not_negative() {
	for (rejected, fault) in [
		(json!([]), TemplateFault::NotAnObject),
		(json!("template"), TemplateFault::NotAnObject),
		(json!({"rev": 0}), TemplateFault::Version),
		(json!({"v": 2, "rev": 0}), TemplateFault::Version),
		(json!({"v": "1", "rev": 0}), TemplateFault::Version),
		(json!({"v": 1.0, "rev": 0}), TemplateFault::Version),
		(json!({"v": 1}), TemplateFault::Revision),
		(json!({"v": 1, "rev": -1}), TemplateFault::Revision),
		(json!({"v": 1, "rev": 0.5}), TemplateFault::Revision),
	] {
		assert_eq!(
			NotificationTemplate::from_value(rejected.clone()),
			Err(fault),
			"{rejected}"
		);
	}
	assert_eq!(
		NotificationTemplate::from_json(b"{\"v\":1,"),
		Err(TemplateFault::Json)
	);
}

#[test]
fn a_template_with_a_non_ascii_member_name_anywhere_is_refused() {
	for rejected in [
		json!({"v": 1, "rev": 0, "strings": {"é": "x"}}),
		json!({"v": 1, "rev": 0, "drop": [{"präsent": "x"}]}),
	] {
		assert_eq!(
			NotificationTemplate::from_value(rejected),
			Err(TemplateFault::NonAsciiKey)
		);
	}
	assert!(NotificationTemplate::from_value(
		json!({"v": 1, "rev": 0, "strings": {"fallback": "Neue Mitteilung · é"}})
	)
	.is_ok());
}

#[test]
fn a_template_may_take_64_kib_as_the_helper_serializes_it_and_no_more() {
	let largest = padded(MAXIMUM_TEMPLATE_SIZE);
	assert_eq!(canonical(&largest).len(), MAXIMUM_TEMPLATE_SIZE);
	assert!(NotificationTemplate::from_value(largest).is_ok());
	assert_eq!(
		NotificationTemplate::from_value(padded(MAXIMUM_TEMPLATE_SIZE + 1)),
		Err(TemplateFault::TooLarge)
	);
}
