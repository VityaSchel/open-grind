use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use relay_protocol::RelayKey;
use serde_json::{json, Map, Value};

use super::{
	Channel, HelperPairing, PairAgainReason, PairingStatus, Renewal, Unanswered,
};
use crate::answer::{Broken, BrokenCause};
use crate::counter::{InboundCounter, OutboundCounter};
use crate::error::PairingError;
use crate::key::{decode_base64url, AccountTag, PairingKey};
use crate::server::{CustomServer, HelperServer};

const OFFICIAL: &str = "official";

impl HelperPairing {
	pub(crate) fn stored(&self) -> Value {
		let mut members = Map::new();
		members.insert("status".to_owned(), status_value(&self.status));
		if let PairingStatus::Renewing(renewal) = &self.status {
			members.insert("renewal".to_owned(), renewal_value(renewal));
		}
		if let Some(current) = &self.current {
			members.insert("current".to_owned(), channel_value(current));
		}
		if let Some(pending) = &self.pending {
			members.insert("pending".to_owned(), channel_value(pending));
		}
		Value::Object(members)
	}

	pub(crate) fn from_stored(
		value: &Value,
	) -> Result<HelperPairing, PairingError> {
		let root = value.as_object().ok_or(PairingError::Stored)?;
		let channel = |name: &str| root.get(name).map(channel_of).transpose();
		let pairing = HelperPairing {
			current: channel("current")?,
			pending: channel("pending")?,
			status: status_of(
				root.get("status").ok_or(PairingError::Stored)?,
				root.get("renewal"),
			)?,
		};
		let consistent = match (&pairing.current, &pairing.pending) {
			(Some(_), _) => !matches!(
				pairing.status,
				PairingStatus::Pairing | PairingStatus::Unpaired
			),
			(None, Some(_)) => pairing.status == PairingStatus::Pairing,
			(None, None) => pairing.status == PairingStatus::Unpaired,
		};
		if !consistent {
			return Err(PairingError::Stored);
		}
		Ok(pairing)
	}
}

fn channel_value(channel: &Channel) -> Value {
	json!({
		"key": channel.key.base64url(),
		"account": channel.account.as_str(),
		"server": channel.server.wire(),
		"sent": channel.sent.last(),
		"received": channel.received.last(),
	})
}

fn channel_of(value: &Value) -> Result<Channel, PairingError> {
	let text = |name: &str| value.get(name).and_then(Value::as_str);
	let number = |name: &str| value.get(name).and_then(Value::as_i64);
	let key = text("key")
		.and_then(decode_base64url)
		.and_then(|bytes| PairingKey::from_bytes(&bytes))
		.ok_or(PairingError::Stored)?;
	let account = text("account")
		.and_then(AccountTag::parse)
		.ok_or(PairingError::Stored)?;
	let server = server_of(value.get("server").ok_or(PairingError::Stored)?)?;
	let sent = number("sent")
		.and_then(|last| OutboundCounter::resume(last).ok())
		.ok_or(PairingError::Stored)?;
	let received = number("received")
		.and_then(|last| InboundCounter::resume(last).ok())
		.ok_or(PairingError::Stored)?;
	Ok(Channel {
		key,
		account,
		server,
		sent,
		received,
	})
}

fn server_of(value: &Value) -> Result<HelperServer, PairingError> {
	if value.as_str() == Some(OFFICIAL) {
		return Ok(HelperServer::Official);
	}
	let text = |name: &str| value.get(name).and_then(Value::as_str);
	let relay_key = text("relayKey")
		.and_then(RelayKey::from_hex)
		.ok_or(PairingError::Stored)?;
	let vapid_key = text("vapidKey")
		.and_then(|key| URL_SAFE_NO_PAD.decode(key).ok())
		.ok_or(PairingError::Stored)?;
	let url = text("url").ok_or(PairingError::Stored)?;
	CustomServer::new(url, relay_key, &vapid_key)
		.map(HelperServer::Custom)
		.map_err(|_| PairingError::Stored)
}

fn status_value(status: &PairingStatus) -> Value {
	match status {
		PairingStatus::Pairing => json!("pairing"),
		PairingStatus::Registering => json!("registering"),
		PairingStatus::Ready => json!("ready"),
		PairingStatus::Unpaired => json!("unpaired"),
		PairingStatus::Outdated => json!("outdated"),
		PairingStatus::Renewing(renewal) => json!({
			"renewing": renewal
				.unanswered
				.map_or(0, |unanswered| unanswered.renewals),
		}),
		PairingStatus::PairAgain(reason) => json!({ "pairAgain": match reason {
			PairAgainReason::Refused => "refused",
			PairAgainReason::Unanswered => "unanswered",
			PairAgainReason::Rejected => "rejected",
		}}),
		PairingStatus::Broken(broken) => json!({ "broken": {
			"cause": match broken.cause {
				BrokenCause::Verification => "verification",
				BrokenCause::Damaged => "damaged",
			},
			"code": broken.code,
			"ts": broken.ts,
		}}),
	}
}

fn renewal_value(renewal: &Renewal) -> Value {
	let mut members = Map::new();
	members.insert("tries".to_owned(), json!(renewal.tries));
	members.insert("nextTry".to_owned(), json!(renewal.next_try));
	if let Some(unanswered) = renewal.unanswered {
		members.insert("since".to_owned(), json!(unanswered.since));
	}
	Value::Object(members)
}

fn renewal_of(renewals: u8, stored: Option<&Value>) -> Option<Renewal> {
	let members = stored?;
	let tries = members.get("tries").and_then(small_number)?;
	let next_try = members.get("nextTry").and_then(Value::as_i64)?;
	let unanswered = match (renewals, members.get("since")) {
		(0, None) => None,
		(1.., Some(since)) => Some(Unanswered {
			renewals,
			since: since.as_i64()?,
		}),
		(0, Some(_)) | (1.., None) => return None,
	};
	Some(Renewal {
		tries,
		next_try,
		unanswered,
	})
}

fn small_number(value: &Value) -> Option<u8> {
	value.as_u64().and_then(|number| u8::try_from(number).ok())
}

fn status_of(
	value: &Value,
	renewal: Option<&Value>,
) -> Result<PairingStatus, PairingError> {
	match value {
		Value::String(name) => match name.as_str() {
			"pairing" => Ok(PairingStatus::Pairing),
			"registering" => Ok(PairingStatus::Registering),
			"ready" => Ok(PairingStatus::Ready),
			"unpaired" => Ok(PairingStatus::Unpaired),
			"outdated" => Ok(PairingStatus::Outdated),
			_ => Err(PairingError::Stored),
		},
		Value::Object(members) if members.len() == 1 => {
			let (name, inner) =
				members.iter().next().ok_or(PairingError::Stored)?;
			match name.as_str() {
				"renewing" => {
					let renewals =
						small_number(inner).ok_or(PairingError::Stored)?;
					Ok(PairingStatus::Renewing(
						renewal_of(renewals, renewal)
							.unwrap_or(Renewal::UNTRIED),
					))
				}
				"pairAgain" => match inner.as_str() {
					Some("refused") => {
						Ok(PairingStatus::PairAgain(PairAgainReason::Refused))
					}
					Some("unanswered") => Ok(PairingStatus::PairAgain(
						PairAgainReason::Unanswered,
					)),
					Some("rejected") => {
						Ok(PairingStatus::PairAgain(PairAgainReason::Rejected))
					}
					_ => Err(PairingError::Stored),
				},
				"broken" => broken_of(inner).map(PairingStatus::Broken),
				_ => Err(PairingError::Stored),
			}
		}
		_ => Err(PairingError::Stored),
	}
}

fn broken_of(value: &Value) -> Result<Broken, PairingError> {
	let cause = match value.get("cause").and_then(Value::as_str) {
		Some("alarm" | "verification") => BrokenCause::Verification,
		Some("damaged") => BrokenCause::Damaged,
		_ => return Err(PairingError::Stored),
	};
	let code = value
		.get("code")
		.and_then(Value::as_str)
		.ok_or(PairingError::Stored)?
		.to_owned();
	let ts = value
		.get("ts")
		.and_then(Value::as_i64)
		.ok_or(PairingError::Stored)?;
	Ok(Broken { cause, code, ts })
}
