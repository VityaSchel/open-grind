use std::ops::RangeInclusive;

use relay_protocol::{
	is_registrable_token, Credential, Enrollment, RelayKey, Stop,
};
use serde_json::{Map, Value};

use crate::error::{Field, LinkError};
use crate::json::unique_object;
use crate::key::{decode_base64url_of_size, AccountTag, PairingKey};
use crate::link::{read_link, Route};
use crate::seal;

const POINT_SIZE: usize = 65;
const APP_KEY_LENGTH: usize = 22;
const APP_KEY_BYTES: usize = 16;
const CODE_MAXIMUM_BYTES: usize = 64;
const RETRY_AFTER_SECONDS: RangeInclusive<i64> = 1..=60 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedAnswer {
	pub candidate: usize,
	pub answer: Answer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
	pub counter: i64,
	pub account: AccountTag,
	pub message: AnswerMessage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnswerMessage {
	Paired(Paired),
	Broken(Broken),
	Refused,
	Later { retry_after_seconds: Option<i64> },
	Unpaired,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paired {
	pub state: EnrollmentState,
	pub enrollment: Enrollment,
	pub relay_key: RelayKey,
	pub fcm_token: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnrollmentState {
	Ready,
	Registering,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broken {
	pub cause: BrokenCause,
	pub code: String,
	pub ts: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrokenCause {
	Verification,
	Damaged,
}

impl Broken {
	pub fn stop(&self) -> Stop {
		match self.cause {
			BrokenCause::Verification => Stop::Unverified,
			BrokenCause::Damaged => Stop::Damaged,
		}
	}
}

pub fn read_answer(
	url: &str,
	candidates: &[&PairingKey],
) -> Result<OpenedAnswer, LinkError> {
	let link = read_link(url)?;
	if link.route != Route::PushHelper {
		return Err(LinkError::Route);
	}
	let (candidate, json) = candidates
		.iter()
		.enumerate()
		.find_map(|(candidate, key)| {
			seal::open(key, Route::PushHelper, &link.sealed)
				.map(|json| (candidate, json))
		})
		.ok_or(LinkError::CannotOpen)?;
	Ok(OpenedAnswer {
		candidate,
		answer: parse_answer(&json)?,
	})
}

pub(crate) fn parse_answer(json: &[u8]) -> Result<Answer, LinkError> {
	let root = unique_object(json).ok_or(LinkError::Json)?;
	let counter = root
		.get("n")
		.and_then(Value::as_i64)
		.filter(|counter| *counter > 0)
		.ok_or(LinkError::Counter)?;
	let account = text(&root, "account")
		.and_then(AccountTag::parse)
		.ok_or(LinkError::Field(Field::Account))?;
	let message =
		match text(&root, "type").ok_or(LinkError::Field(Field::Type))? {
			"paired" => AnswerMessage::Paired(paired(&root)?),
			"broken" => AnswerMessage::Broken(broken(&root)?),
			"refused" => AnswerMessage::Refused,
			"later" => AnswerMessage::Later {
				retry_after_seconds: retry_after_seconds(&root)?,
			},
			"unpaired" => AnswerMessage::Unpaired,
			_ => return Err(LinkError::UnknownType),
		};
	Ok(Answer {
		counter,
		account,
		message,
	})
}

fn paired(root: &Map<String, Value>) -> Result<Paired, LinkError> {
	let state = match text(root, "state") {
		Some("ready") => EnrollmentState::Ready,
		Some("registering") => EnrollmentState::Registering,
		_ => return Err(LinkError::Field(Field::State)),
	};
	let p256dh = text(root, "p256dh")
		.filter(|p256dh| is_point(p256dh))
		.ok_or(LinkError::Field(Field::P256dh))?;
	let app_key = text(root, "appKey")
		.filter(|app_key| is_app_key(app_key))
		.ok_or(LinkError::Field(Field::AppKey))?;
	let relay_key = text(root, "relayKey")
		.and_then(|hex| RelayKey::from_hex(hex).filter(|key| key.hex() == hex))
		.ok_or(LinkError::Field(Field::RelayKey))?;
	let fcm_token = match root.get("fcmToken") {
		None | Some(Value::Null) => None,
		Some(Value::String(token)) if is_registrable_token(token) => {
			Some(token.clone())
		}
		Some(_) => return Err(LinkError::Field(Field::FcmToken)),
	};
	Ok(Paired {
		state,
		enrollment: Enrollment {
			to: None,
			p256dh: p256dh.to_owned(),
			credential: Credential::AppKey(app_key.to_owned()),
		},
		relay_key,
		fcm_token,
	})
}

fn broken(root: &Map<String, Value>) -> Result<Broken, LinkError> {
	let cause = match text(root, "cause") {
		Some("verification") => BrokenCause::Verification,
		_ => return Err(LinkError::Field(Field::Cause)),
	};
	let code = text(root, "code")
		.filter(|code| is_stop_code(code))
		.ok_or(LinkError::Field(Field::Code))?;
	let ts = root
		.get("ts")
		.and_then(Value::as_i64)
		.ok_or(LinkError::Field(Field::Ts))?;
	Ok(Broken {
		cause,
		code: code.to_owned(),
		ts,
	})
}

fn retry_after_seconds(
	root: &Map<String, Value>,
) -> Result<Option<i64>, LinkError> {
	root.get("retryAfter")
		.map(|retry_after| {
			retry_after
				.as_i64()
				.filter(|seconds| RETRY_AFTER_SECONDS.contains(seconds))
				.ok_or(LinkError::Field(Field::RetryAfter))
		})
		.transpose()
}

fn text<'a>(root: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
	root.get(name).and_then(Value::as_str)
}

fn is_point(text: &str) -> bool {
	decode_base64url_of_size(text, POINT_SIZE)
		.is_some_and(|bytes| RelayKey::from_bytes(&bytes).is_some())
}

fn is_app_key(text: &str) -> bool {
	text.len() == APP_KEY_LENGTH
		&& decode_base64url_of_size(text, APP_KEY_BYTES).is_some()
}

fn is_stop_code(code: &str) -> bool {
	(1..=CODE_MAXIMUM_BYTES).contains(&code.len())
		&& code.bytes().all(
			|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b':' | b'-'),
		)
}

#[cfg(test)]
mod tests;
