use std::collections::BTreeMap;

use boring2::sha::Sha256;
use serde_json::{Map, Value};

use crate::backends::Preference;

const VALUES: &str = "values";
const SEALED: &str = "sealed";
const LEGACY_DIGEST: &str = "legacy_digest";
const TEXT: &str = "text";
const NUMBER: &str = "number";
const FLAG: &str = "flag";
const LIST: &str = "list";
const PRIMARY: &str = "primary";
const ALTERNATE: &str = "alternate";
const ALTERNATE_SUFFIX: &str = ".alternate";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Slot {
	Primary,
	Alternate,
}

impl Slot {
	pub(crate) const BOTH: [Slot; 2] = [Slot::Primary, Slot::Alternate];

	pub(crate) fn account(self, key: &str) -> String {
		match self {
			Slot::Primary => key.to_owned(),
			Slot::Alternate => format!("{key}{ALTERNATE_SUFFIX}"),
		}
	}

	pub(crate) fn other(self) -> Slot {
		match self {
			Slot::Primary => Slot::Alternate,
			Slot::Alternate => Slot::Primary,
		}
	}

	fn wire(self) -> &'static str {
		match self {
			Slot::Primary => PRIMARY,
			Slot::Alternate => ALTERNATE,
		}
	}

	fn of_wire(wire: &str) -> Option<Slot> {
		Slot::BOTH.into_iter().find(|slot| slot.wire() == wire)
	}
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Table {
	pub(crate) values: BTreeMap<String, Preference>,
	pub(crate) sealed: BTreeMap<String, Slot>,
	pub(crate) legacy_digest: BTreeMap<String, String>,
}

impl Table {
	pub(crate) fn encode(&self) -> String {
		let values: Map<String, Value> = self
			.values
			.iter()
			.map(|(key, value)| (key.clone(), encoded(value)))
			.collect();
		let sealed: Map<String, Value> = self
			.sealed
			.iter()
			.map(|(key, slot)| (key.clone(), Value::from(slot.wire())))
			.collect();
		let mut root = Map::new();
		root.insert(VALUES.to_owned(), Value::Object(values));
		root.insert(SEALED.to_owned(), Value::Object(sealed));
		if !self.legacy_digest.is_empty() {
			let legacy_digest: Map<String, Value> = self
				.legacy_digest
				.iter()
				.map(|(key, digest)| {
					(key.clone(), Value::from(digest.as_str()))
				})
				.collect();
			root.insert(LEGACY_DIGEST.to_owned(), Value::Object(legacy_digest));
		}
		Value::Object(root).to_string()
	}

	pub(crate) fn decode(text: &str) -> Option<Table> {
		let Ok(Value::Object(root)) = serde_json::from_str(text) else {
			return None;
		};
		let values = root
			.get(VALUES)?
			.as_object()?
			.iter()
			.filter_map(|(key, value)| Some((key.clone(), decoded(value)?)))
			.collect();
		let sealed = root
			.get(SEALED)?
			.as_object()?
			.iter()
			.filter_map(|(key, slot)| {
				Some((key.clone(), Slot::of_wire(slot.as_str()?)?))
			})
			.collect();
		let legacy_digest = match root.get(LEGACY_DIGEST) {
			None => BTreeMap::new(),
			Some(digest) => digest
				.as_object()?
				.iter()
				.map(|(key, digest)| {
					Some((key.clone(), digest.as_str()?.to_owned()))
				})
				.collect::<Option<_>>()?,
		};
		Some(Table {
			values,
			sealed,
			legacy_digest,
		})
	}
}

pub(crate) fn digest(value: &Preference) -> String {
	let mut hasher = Sha256::new();
	hasher.update(encoded(value).to_string().as_bytes());
	hasher
		.finish()
		.iter()
		.map(|byte| format!("{byte:02x}"))
		.collect()
}

fn encoded(value: &Preference) -> Value {
	let (kind, value) = match value {
		Preference::Text(text) => (TEXT, Value::from(text.as_str())),
		Preference::Number(number) => (NUMBER, Value::from(*number)),
		Preference::Flag(flag) => (FLAG, Value::from(*flag)),
		Preference::List(list) => (
			LIST,
			Value::Array(
				list.iter().map(|item| Value::from(item.as_str())).collect(),
			),
		),
	};
	let mut wrapped = Map::new();
	wrapped.insert(kind.to_owned(), value);
	Value::Object(wrapped)
}

fn decoded(value: &Value) -> Option<Preference> {
	let wrapped = value.as_object()?;
	let (kind, value) = wrapped.iter().next()?;
	match kind.as_str() {
		TEXT => Some(Preference::Text(value.as_str()?.to_owned())),
		NUMBER => Some(Preference::Number(value.as_i64()?)),
		FLAG => Some(Preference::Flag(value.as_bool()?)),
		LIST => Some(Preference::List(
			value
				.as_array()?
				.iter()
				.map(|item| item.as_str().map(str::to_owned))
				.collect::<Option<Vec<_>>>()?,
		)),
		_ => None,
	}
}

#[cfg(test)]
mod tests {
	use super::{Slot, Table};
	use crate::backends::Preference;

	#[test]
	fn a_table_reads_back_every_kind_of_value_and_its_sealed_slots() {
		let table = Table {
			values: [
				(
					"instance".to_owned(),
					Preference::Text("relay-a".to_owned()),
				),
				("last_check".to_owned(), Preference::Number(-7)),
				("reenroll".to_owned(), Preference::Flag(true)),
				(
					"registered".to_owned(),
					Preference::List(vec![
						"id:a".to_owned(),
						"id:b".to_owned(),
					]),
				),
			]
			.into(),
			sealed: [
				("auth".to_owned(), Slot::Primary),
				("ua_key".to_owned(), Slot::Alternate),
			]
			.into(),
			legacy_digest: [(
				"instance".to_owned(),
				super::digest(&Preference::Text("relay-a".to_owned())),
			)]
			.into(),
		};
		assert_eq!(Table::decode(&table.encode()), Some(table));
	}

	#[test]
	fn a_damaged_table_reads_as_none() {
		for text in ["", "[]", r#"{"values":{}}"#, "{"] {
			assert_eq!(Table::decode(text), None, "{text}");
		}
	}

	#[test]
	fn the_alternate_slot_has_its_own_account_and_the_primary_keeps_the_name() {
		assert_eq!(Slot::Primary.account("auth"), "auth");
		assert_eq!(Slot::Alternate.account("auth"), "auth.alternate");
		assert_eq!(Slot::Primary.other(), Slot::Alternate);
		assert_eq!(Slot::Alternate.other(), Slot::Primary);
	}
}
