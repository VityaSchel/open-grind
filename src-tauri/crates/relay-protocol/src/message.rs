use std::collections::BTreeMap;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde_json::{Map, Value};

use crate::relay_key::RelayKey;
use crate::resync_ts::RESYNC_SKEW_SECONDS;

const PROOF_CODE_LENGTH: usize = 22;
const PROOF_CODE_BYTES: usize = 16;
const ALARM_REASON_MAX_BYTES: usize = 64;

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
	Proof {
		ts: i64,
		code: String,
	},
	Alarm {
		ts: i64,
		reason: String,
	},
	Reenroll {
		ts: i64,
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
			"proof" => proof(ts, &root),
			"alarm" => alarm(ts, &root),
			"reenroll" => Some(RelayMessage::Reenroll { ts }),
			_ => None,
		}
	}

	pub fn ts(&self) -> i64 {
		match self {
			RelayMessage::Push { ts, .. }
			| RelayMessage::Resync { ts, .. }
			| RelayMessage::Proof { ts, .. }
			| RelayMessage::Alarm { ts, .. }
			| RelayMessage::Reenroll { ts } => *ts,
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

fn proof(ts: i64, root: &Map<String, Value>) -> Option<RelayMessage> {
	let code = root
		.get("code")?
		.as_str()
		.filter(|code| is_proof_code(code))?;
	Some(RelayMessage::Proof {
		ts,
		code: code.to_owned(),
	})
}

fn alarm(ts: i64, root: &Map<String, Value>) -> Option<RelayMessage> {
	let reason = root
		.get("reason")?
		.as_str()
		.filter(|reason| is_alarm_reason(reason))?;
	Some(RelayMessage::Alarm {
		ts,
		reason: reason.to_owned(),
	})
}

fn is_alarm_reason(reason: &str) -> bool {
	(1..=ALARM_REASON_MAX_BYTES).contains(&reason.len())
		&& reason.bytes().all(
			|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b':' | b'-'),
		)
}

pub fn is_fresh(ts: i64, now_seconds: i64) -> bool {
	now_seconds.abs_diff(ts) <= RESYNC_SKEW_SECONDS.unsigned_abs()
}

fn is_proof_code(code: &str) -> bool {
	code.len() == PROOF_CODE_LENGTH
		&& URL_SAFE_NO_PAD.decode(code).is_ok_and(|bytes| {
			bytes.len() == PROOF_CODE_BYTES
				&& URL_SAFE_NO_PAD.encode(bytes) == code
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
