#[cfg(target_os = "android")]
#[allow(
	clippy::disallowed_methods,
	reason = "Kotlin's StopGate admits each call before it crosses JNI"
)]
mod android;

use std::time::Duration;

use push_client::{
	Anchors, Answered, Confirmation, Conflict, PushError, Registration,
	ServerConfig, ServerKeys, Transient, VerificationFailure,
};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ServerOutcome {
	Done,
	Retry,
	Unverified,
	Gone,
	CredentialRejected,
	DestinationRejected,
	DestinationFull,
	Exists,
	Refused,
	KeysChanged,
	Outdated,
	Paused,
}

impl ServerOutcome {
	pub(super) const fn code(self) -> i32 {
		match self {
			Self::Done => 0,
			Self::Retry => 1,
			Self::Unverified => 2,
			Self::Gone => 3,
			Self::CredentialRejected => 4,
			Self::DestinationRejected => 5,
			Self::DestinationFull => 6,
			Self::Exists => 7,
			Self::Refused => 8,
			Self::KeysChanged => 9,
			Self::Outdated => 10,
			Self::Paused => 11,
		}
	}
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum RecordState {
	Registering,
	Ready,
	Rejected,
}

#[derive(PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct ServerReply {
	outcome: i32,
	#[serde(skip_serializing_if = "Option::is_none")]
	retry_after_ms: Option<u64>,
	#[serde(skip_serializing_if = "Option::is_none")]
	relay_key: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	vapid_key: Option<String>,
	#[serde(skip_serializing_if = "Option::is_none")]
	state: Option<RecordState>,
	#[serde(skip_serializing_if = "Option::is_none")]
	fcm_token: Option<String>,
}

impl ServerReply {
	const fn of(outcome: ServerOutcome) -> Self {
		Self {
			outcome: outcome.code(),
			retry_after_ms: None,
			relay_key: None,
			vapid_key: None,
			state: None,
			fcm_token: None,
		}
	}

	fn failed(error: PushError) -> Self {
		let (outcome, retry_after) = classified(error);
		Self {
			retry_after_ms: retry_after.map(|wait| {
				u64::try_from(wait.as_millis()).unwrap_or(u64::MAX)
			}),
			..Self::of(outcome)
		}
	}

	fn with_keys(outcome: ServerOutcome, keys: &ServerKeys) -> Self {
		Self::of(outcome).under(Some(keys))
	}

	fn under(self, keys: Option<&ServerKeys>) -> Self {
		Self {
			relay_key: keys.map(|keys| keys.relay_key.hex()),
			vapid_key: keys.map(|keys| keys.vapid_key.base64url()),
			..self
		}
	}

	fn in_state(state: RecordState, fcm_token: Option<String>) -> Self {
		Self {
			state: Some(state),
			fcm_token,
			..Self::of(ServerOutcome::Done)
		}
	}

	fn json(&self) -> String {
		serde_json::to_string(self).unwrap_or_else(|_| {
			format!("{{\"outcome\":{}}}", ServerOutcome::Refused.code())
		})
	}
}

const fn attested(server: &ServerConfig<'_>) -> bool {
	match server.anchors {
		Anchors::Official(_) => true,
		Anchors::Custom(_) => false,
	}
}

fn classified(error: PushError) -> (ServerOutcome, Option<Duration>) {
	match error {
		PushError::Verification(VerificationFailure::DigestNotAllowed) => {
			(ServerOutcome::Outdated, None)
		}
		PushError::Verification(_) => (ServerOutcome::Unverified, None),
		PushError::Paused => (ServerOutcome::Paused, None),
		PushError::Transient(transient) => {
			(ServerOutcome::Retry, retry_after(transient))
		}
		PushError::Gone => (ServerOutcome::Gone, None),
		PushError::CredentialRejected => {
			(ServerOutcome::CredentialRejected, None)
		}
		PushError::DestinationRejected => {
			(ServerOutcome::DestinationRejected, None)
		}
		PushError::Conflict(Conflict::DestinationFull) => {
			(ServerOutcome::DestinationFull, None)
		}
		PushError::Conflict(Conflict::Exists) => (ServerOutcome::Exists, None),
		PushError::Request(_) => (ServerOutcome::Refused, None),
	}
}

fn retry_after(transient: Transient) -> Option<Duration> {
	match transient {
		Transient::RateLimited { retry_after }
		| Transient::Unavailable { retry_after } => retry_after,
		Transient::Network
		| Transient::Timeout
		| Transient::Tls
		| Transient::Gate(_)
		| Transient::ServerError { .. }
		| Transient::UnexpectedStatus { .. }
		| Transient::MalformedResponse => None,
	}
}

fn keys_reply(result: Result<ServerKeys, PushError>) -> ServerReply {
	match result {
		Ok(keys) => ServerReply::with_keys(ServerOutcome::Done, &keys),
		Err(error) => ServerReply::failed(error),
	}
}

fn check_reply(
	result: Result<ServerKeys, PushError>,
	pinned_relay_key: &str,
) -> ServerReply {
	match result {
		Ok(keys)
			if keys.relay_key.hex().eq_ignore_ascii_case(pinned_relay_key) =>
		{
			ServerReply::with_keys(ServerOutcome::Done, &keys)
		}
		Ok(keys) => ServerReply::with_keys(ServerOutcome::KeysChanged, &keys),
		Err(error) => ServerReply::failed(error),
	}
}

fn done_reply(result: Result<(), PushError>) -> ServerReply {
	match result {
		Ok(()) => ServerReply::of(ServerOutcome::Done),
		Err(error) => ServerReply::failed(error),
	}
}

fn confirmation_reply(result: Result<Confirmation, PushError>) -> ServerReply {
	match result {
		Ok(Confirmation::Token(token)) => {
			ServerReply::in_state(RecordState::Ready, Some(token))
		}
		Ok(Confirmation::Registering) => {
			ServerReply::in_state(RecordState::Registering, None)
		}
		Err(error) => ServerReply::failed(error),
	}
}

fn update_reply(answered: Answered<()>) -> ServerReply {
	done_reply(answered.outcome).under(answered.keys.as_ref())
}

fn registration_reply(answered: Answered<Registration>) -> ServerReply {
	let reply = match answered.outcome {
		Ok(Registration::Ready(token)) => {
			ServerReply::in_state(RecordState::Ready, Some(token))
		}
		Ok(Registration::Registering) => {
			ServerReply::in_state(RecordState::Registering, None)
		}
		Ok(Registration::Rejected) => {
			ServerReply::in_state(RecordState::Rejected, None)
		}
		Err(error) => ServerReply::failed(error),
	};
	reply.under(answered.keys.as_ref())
}

#[cfg(test)]
mod tests;
