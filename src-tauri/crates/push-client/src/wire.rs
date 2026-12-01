use std::fmt;

use relay_protocol::{is_registrable_token, Credential};
use serde::{Deserialize, Serialize};

use crate::error::Transient;

#[derive(Clone, PartialEq, Eq)]
pub enum Destination {
	Apns(String),
	WebPush(String),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Subscription {
	pub to: Destination,
	pub p256dh: String,
	pub auth: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Record {
	pub p256dh: String,
	pub credential: Credential,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LookupApp {
	Helper,
}

#[derive(Clone, Copy)]
pub struct Confirm<'a> {
	pub subscription: &'a Subscription,
	pub code: &'a str,
}

#[derive(Clone, Copy)]
pub struct Lookup<'a> {
	pub record: &'a Record,
	pub app: Option<LookupApp>,
}

#[derive(Clone, Copy)]
pub struct Update<'a> {
	pub current: &'a Subscription,
	pub new: &'a Subscription,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Confirmation {
	Token(String),
	Registering,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Registration {
	Registering,
	Ready(String),
	Rejected,
}

#[derive(Serialize)]
enum DestinationBody<'a> {
	#[serde(rename = "apns")]
	Apns(&'a str),
	#[serde(rename = "webpush")]
	WebPush(&'a str),
}

#[derive(Serialize)]
struct SubscriptionBody<'a> {
	to: DestinationBody<'a>,
	p256dh: &'a str,
	auth: &'a str,
}

#[derive(Serialize)]
struct ConfirmBody<'a> {
	#[serde(flatten)]
	subscription: SubscriptionBody<'a>,
	code: &'a str,
}

#[derive(Serialize)]
enum CredentialBody<'a> {
	#[serde(rename = "auth")]
	Auth(&'a str),
	#[serde(rename = "appKey")]
	AppKey(&'a str),
}

#[derive(Serialize)]
struct RecordBody<'a> {
	p256dh: &'a str,
	#[serde(flatten)]
	credential: CredentialBody<'a>,
}

#[derive(Serialize)]
struct LookupRequestBody<'a> {
	#[serde(flatten)]
	record: RecordBody<'a>,
	#[serde(skip_serializing_if = "Option::is_none")]
	app: Option<LookupApp>,
}

#[derive(Serialize)]
struct UpdateBody<'a> {
	p256dh: &'a str,
	auth: &'a str,
	new: SubscriptionBody<'a>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TokenBody {
	fcm_token: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LookupBody {
	state: String,
	fcm_token: Option<String>,
}

impl Subscription {
	fn body(&self) -> SubscriptionBody<'_> {
		SubscriptionBody {
			to: match &self.to {
				Destination::Apns(token) => DestinationBody::Apns(token),
				Destination::WebPush(url) => DestinationBody::WebPush(url),
			},
			p256dh: &self.p256dh,
			auth: &self.auth,
		}
	}
}

impl Record {
	fn body(&self) -> RecordBody<'_> {
		RecordBody {
			p256dh: &self.p256dh,
			credential: match &self.credential {
				Credential::Auth(auth) => CredentialBody::Auth(auth),
				Credential::AppKey(app_key) => CredentialBody::AppKey(app_key),
			},
		}
	}
}

fn json(body: &impl Serialize) -> Vec<u8> {
	serde_json::to_vec(body).expect("request bodies serialize")
}

pub(crate) fn enroll_body(subscription: &Subscription) -> Vec<u8> {
	json(&subscription.body())
}

pub(crate) fn confirm_body(confirm: &Confirm<'_>) -> Vec<u8> {
	json(&ConfirmBody {
		subscription: confirm.subscription.body(),
		code: confirm.code,
	})
}

pub(crate) fn record_body(record: &Record) -> Vec<u8> {
	json(&record.body())
}

pub(crate) fn lookup_body(lookup: &Lookup<'_>) -> Vec<u8> {
	json(&LookupRequestBody {
		record: lookup.record.body(),
		app: lookup.app,
	})
}

pub(crate) fn update_body(update: &Update<'_>) -> Vec<u8> {
	json(&UpdateBody {
		p256dh: &update.current.p256dh,
		auth: &update.current.auth,
		new: update.new.body(),
	})
}

pub(crate) fn fcm_token(body: &[u8]) -> Result<String, Transient> {
	serde_json::from_slice::<TokenBody>(body)
		.ok()
		.map(|TokenBody { fcm_token }| fcm_token)
		.filter(|token| is_registrable_token(token))
		.ok_or(Transient::MalformedResponse)
}

pub(crate) fn registration(body: &[u8]) -> Result<Registration, Transient> {
	let LookupBody { state, fcm_token } = serde_json::from_slice(body)
		.map_err(|_| Transient::MalformedResponse)?;
	match state.as_str() {
		"registering" => Ok(Registration::Registering),
		"rejected" => Ok(Registration::Rejected),
		"ready" => fcm_token
			.filter(|token| is_registrable_token(token))
			.map(Registration::Ready)
			.ok_or(Transient::MalformedResponse),
		_ => Err(Transient::MalformedResponse),
	}
}

impl fmt::Debug for Destination {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(match self {
			Destination::Apns(_) => "Apns(..)",
			Destination::WebPush(_) => "WebPush(..)",
		})
	}
}

impl fmt::Debug for Subscription {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter
			.debug_struct("Subscription")
			.field("to", &self.to)
			.finish_non_exhaustive()
	}
}

impl fmt::Debug for Record {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter
			.debug_struct("Record")
			.field("credential", &self.credential)
			.finish_non_exhaustive()
	}
}

impl fmt::Debug for Confirmation {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(match self {
			Confirmation::Token(_) => "Token(..)",
			Confirmation::Registering => "Registering",
		})
	}
}

impl fmt::Debug for Registration {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		formatter.write_str(match self {
			Registration::Registering => "Registering",
			Registration::Ready(_) => "Ready(..)",
			Registration::Rejected => "Rejected",
		})
	}
}

#[cfg(test)]
mod tests;
