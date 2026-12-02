use std::fmt;

use serde::de::{self, Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::{Map, Value};

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

pub(crate) fn canonical(value: &Value) -> Vec<u8> {
	let mut out = Vec::new();
	write_value(value, &mut out);
	out
}

fn write_value(value: &Value, out: &mut Vec<u8>) {
	match value {
		Value::Null => out.extend_from_slice(b"null"),
		Value::Bool(true) => out.extend_from_slice(b"true"),
		Value::Bool(false) => out.extend_from_slice(b"false"),
		Value::Number(number) => {
			out.extend_from_slice(number.to_string().as_bytes())
		}
		Value::String(text) => write_string(text, out),
		Value::Array(elements) => {
			out.push(b'[');
			for (position, element) in elements.iter().enumerate() {
				if position > 0 {
					out.push(b',');
				}
				write_value(element, out);
			}
			out.push(b']');
		}
		Value::Object(members) => {
			let mut names: Vec<&String> = members.keys().collect();
			names.sort();
			out.push(b'{');
			for (position, name) in names.into_iter().enumerate() {
				if position > 0 {
					out.push(b',');
				}
				write_string(name, out);
				out.push(b':');
				write_value(&members[name], out);
			}
			out.push(b'}');
		}
	}
}

fn write_string(text: &str, out: &mut Vec<u8>) {
	out.push(b'"');
	for &byte in text.as_bytes() {
		match byte {
			b'"' | b'\\' => {
				out.push(b'\\');
				out.push(byte);
			}
			0x00..=0x1f => {
				out.extend_from_slice(b"\\u00");
				out.push(HEX_DIGITS[usize::from(byte >> 4)]);
				out.push(HEX_DIGITS[usize::from(byte & 0x0f)]);
			}
			_ => out.push(byte),
		}
	}
	out.push(b'"');
}

pub(crate) fn unique_object(json: &[u8]) -> Option<Map<String, Value>> {
	serde_json::from_slice::<UniqueObject>(json)
		.ok()
		.map(|object| object.0)
}

struct UniqueObject(Map<String, Value>);

impl<'de> Deserialize<'de> for UniqueObject {
	fn deserialize<D: Deserializer<'de>>(
		deserializer: D,
	) -> Result<UniqueObject, D::Error> {
		deserializer.deserialize_map(UniqueObjectVisitor)
	}
}

struct UniqueObjectVisitor;

impl<'de> Visitor<'de> for UniqueObjectVisitor {
	type Value = UniqueObject;

	fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str("an object whose member names are unique")
	}

	fn visit_map<A: MapAccess<'de>>(
		self,
		mut access: A,
	) -> Result<UniqueObject, A::Error> {
		let mut members = Map::new();
		while let Some(name) = access.next_key::<String>()? {
			if members.contains_key(&name) {
				return Err(de::Error::custom("duplicate member name"));
			}
			let value = access.next_value::<Value>()?;
			members.insert(name, value);
		}
		Ok(UniqueObject(members))
	}
}

#[cfg(test)]
mod tests;
