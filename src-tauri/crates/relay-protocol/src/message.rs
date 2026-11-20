use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::relay_key::RelayKey;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayMessage {
	Push {
		ts: i64,
		data: BTreeMap<String, String>,
	},
	Resync {
		ts: i64,
		fcm_token: String,
		relay_key: RelayKey,
	},
}

impl RelayMessage {
	pub fn parse(json: &[u8]) -> Option<RelayMessage> {
		let text = String::from_utf8_lossy(json);
		let Ok(Value::Object(root)) = serde_json::from_str(&text) else {
			return None;
		};
		let ts = root.get("ts")?.as_i64()?;
		match root.get("type")?.as_str()? {
			"push" => Some(RelayMessage::Push {
				ts,
				data: string_entries(root.get("data")?.as_object()?),
			}),
			"resync" => resync(ts, &root),
			_ => None,
		}
	}

	pub fn ts(&self) -> i64 {
		match self {
			RelayMessage::Push { ts, .. } | RelayMessage::Resync { ts, .. } => {
				*ts
			}
		}
	}
}

fn resync(ts: i64, root: &Map<String, Value>) -> Option<RelayMessage> {
	let fcm_token = root
		.get("fcmToken")?
		.as_str()
		.filter(|token| is_registrable_token(token))?;
	let relay_key = RelayKey::from_hex(root.get("relayKey")?.as_str()?)?;
	Some(RelayMessage::Resync {
		ts,
		fcm_token: fcm_token.to_owned(),
		relay_key,
	})
}

fn string_entries(data: &Map<String, Value>) -> BTreeMap<String, String> {
	data.iter()
		.filter_map(|(key, value)| {
			Some((key.clone(), value.as_str()?.to_owned()))
		})
		.collect()
}

pub fn is_registrable_token(token: &str) -> bool {
	if !token.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
		return false;
	}
	token
		.find(':')
		.is_some_and(|separator| separator > 0 && separator < token.len() - 1)
}

#[cfg(test)]
mod tests;
