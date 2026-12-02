use std::collections::BTreeMap;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use boring2::sha::Sha256;
use serde_json::{Map, Value};

use crate::relay_key::RelayKey;
use crate::resync_ts::RESYNC_SKEW_SECONDS;

const PROOF_CODE_LENGTH: usize = 22;
const PROOF_CODE_BYTES: usize = 16;
pub const ENROLLMENT_DIGEST_BYTES: usize = 32;
const FORGOTTEN_DOMAIN: &[u8] = b"og-forgotten-v1";
const P256DH_BYTES: usize = 65;
const AUTH_BYTES: usize = 16;
const FORGOTTEN_FIELDS: [&str; 3] = ["enrollment", "ts", "type"];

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
	Reenroll {
		ts: i64,
	},
	Forgotten {
		ts: i64,
		enrollment: [u8; ENROLLMENT_DIGEST_BYTES],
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
			"reenroll" => Some(RelayMessage::Reenroll { ts }),
			"forgotten" => forgotten(ts, &root),
			_ => None,
		}
	}

	pub fn ts(&self) -> i64 {
		match self {
			RelayMessage::Push { ts, .. }
			| RelayMessage::Resync { ts, .. }
			| RelayMessage::Proof { ts, .. }
			| RelayMessage::Reenroll { ts }
			| RelayMessage::Forgotten { ts, .. } => *ts,
		}
	}

	pub fn forgets(&self, p256dh: &[u8], auth: &[u8]) -> bool {
		p256dh.len() == P256DH_BYTES
			&& auth.len() == AUTH_BYTES
			&& matches!(
				self,
				RelayMessage::Forgotten { enrollment, .. }
					if *enrollment == forgotten_enrollment(p256dh, auth)
			)
	}

	pub fn forgotten_json(ts: i64, p256dh: &[u8], auth: &[u8]) -> String {
		format!(
			r#"{{"type":"forgotten","ts":{ts},"enrollment":"{}"}}"#,
			URL_SAFE_NO_PAD.encode(forgotten_enrollment(p256dh, auth))
		)
	}
}

pub fn forgotten_enrollment(
	p256dh: &[u8],
	auth: &[u8],
) -> [u8; ENROLLMENT_DIGEST_BYTES] {
	let mut digest = Sha256::new();
	digest.update(FORGOTTEN_DOMAIN);
	digest.update(p256dh);
	digest.update(auth);
	digest.finish()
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

fn forgotten(ts: i64, root: &Map<String, Value>) -> Option<RelayMessage> {
	if root.len() != FORGOTTEN_FIELDS.len()
		|| !FORGOTTEN_FIELDS
			.iter()
			.all(|field| root.contains_key(*field))
	{
		return None;
	}
	let enrollment = enrollment_digest(root.get("enrollment")?.as_str()?)?;
	Some(RelayMessage::Forgotten { ts, enrollment })
}

fn enrollment_digest(text: &str) -> Option<[u8; ENROLLMENT_DIGEST_BYTES]> {
	URL_SAFE_NO_PAD.decode(text).ok()?.try_into().ok()
}

pub fn is_fresh(ts: i64, now_seconds: i64) -> bool {
	now_seconds.abs_diff(ts) <= RESYNC_SKEW_SECONDS.unsigned_abs()
}

pub fn is_proof_code(code: &str) -> bool {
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
