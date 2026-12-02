use serde_json::Value;

use crate::error::TemplateFault;
use crate::json::canonical;

pub const MAXIMUM_TEMPLATE_SIZE: usize = 64 * 1024;
const TEMPLATE_VERSION: i64 = 1;

#[derive(Debug, Clone, PartialEq)]
pub struct NotificationTemplate {
	source: Value,
	revision: i64,
}

impl NotificationTemplate {
	pub fn from_json(
		json: &[u8],
	) -> Result<NotificationTemplate, TemplateFault> {
		let source =
			serde_json::from_slice(json).map_err(|_| TemplateFault::Json)?;
		NotificationTemplate::from_value(source)
	}

	pub fn from_value(
		source: Value,
	) -> Result<NotificationTemplate, TemplateFault> {
		let Value::Object(root) = &source else {
			return Err(TemplateFault::NotAnObject);
		};
		if root.get("v").and_then(Value::as_i64) != Some(TEMPLATE_VERSION) {
			return Err(TemplateFault::Version);
		}
		let revision = root
			.get("rev")
			.and_then(Value::as_i64)
			.filter(|revision| *revision >= 0)
			.ok_or(TemplateFault::Revision)?;
		if !has_ascii_names(&source) {
			return Err(TemplateFault::NonAsciiKey);
		}
		if canonical(&source).len() > MAXIMUM_TEMPLATE_SIZE {
			return Err(TemplateFault::TooLarge);
		}
		Ok(NotificationTemplate { source, revision })
	}

	pub fn revision(&self) -> i64 {
		self.revision
	}

	pub(crate) fn source(&self) -> &Value {
		&self.source
	}
}

fn has_ascii_names(value: &Value) -> bool {
	match value {
		Value::Object(members) => members
			.iter()
			.all(|(name, member)| name.is_ascii() && has_ascii_names(member)),
		Value::Array(elements) => elements.iter().all(has_ascii_names),
		Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
			true
		}
	}
}

#[cfg(test)]
mod tests;
