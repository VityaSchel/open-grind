use std::fmt;
use std::time::Duration;

use http::StatusCode;
use relay_protocol::Stop;
use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushError {
	Verification(VerificationFailure),
	Paused,
	Transient(Transient),
	Gone,
	CredentialRejected,
	DestinationRejected,
	Request(RequestFault),
	Conflict(Conflict),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestFault {
	Malformed,
	TooLarge,
	Unexpected { status: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationFailure {
	Claim(Claim),
	KeysBinding,
	DigestNotAllowed,
	KeysMismatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Claim {
	Issuer,
	Nonce,
	SoftwareName,
	DebugStatus,
	HardwareModel,
	SecureBoot,
	MemoryMonitoring,
	ImageDigest,
	RestartPolicy,
	EnvOverride,
	CmdOverride,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateFailure {
	Malformed,
	Algorithm,
	CertificateChain,
	AttestationRoot,
	Signature,
	Expired,
	NotYetValid,
	IssuedAt,
	BeforeFloor,
	Audience,
	ProjectId,
	TlsBinding,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transient {
	Network,
	Timeout,
	Tls,
	Gate(GateFailure),
	RateLimited { retry_after: Option<Duration> },
	Unavailable { retry_after: Option<Duration> },
	ServerError { status: u16 },
	UnexpectedStatus { status: u16 },
	MalformedResponse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conflict {
	DestinationFull,
	Exists,
}

impl PushError {
	pub fn stop(&self) -> Option<Stop> {
		match self {
			PushError::Verification(VerificationFailure::DigestNotAllowed) => {
				Some(Stop::Outdated)
			}
			PushError::Verification(_) => Some(Stop::Unverified),
			PushError::Paused
			| PushError::Transient(_)
			| PushError::Gone
			| PushError::CredentialRejected
			| PushError::DestinationRejected
			| PushError::Request(_)
			| PushError::Conflict(_) => None,
		}
	}
}

impl fmt::Display for PushError {
	fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
		fmt::Debug::fmt(self, formatter)
	}
}

impl std::error::Error for PushError {}

impl From<VerificationFailure> for PushError {
	fn from(failure: VerificationFailure) -> PushError {
		PushError::Verification(failure)
	}
}

impl From<Claim> for PushError {
	fn from(claim: Claim) -> PushError {
		PushError::Verification(VerificationFailure::Claim(claim))
	}
}

impl From<GateFailure> for PushError {
	fn from(failure: GateFailure) -> PushError {
		PushError::Transient(Transient::Gate(failure))
	}
}

impl From<Transient> for PushError {
	fn from(transient: Transient) -> PushError {
		PushError::Transient(transient)
	}
}

impl Transient {
	pub(crate) fn without_retry_after(self) -> Transient {
		match self {
			Transient::RateLimited { .. } => {
				Transient::RateLimited { retry_after: None }
			}
			Transient::Unavailable { .. } => {
				Transient::Unavailable { retry_after: None }
			}
			other => other,
		}
	}
}

pub(crate) fn transient(
	status: StatusCode,
	retry_after: Option<Duration>,
) -> Transient {
	match status.as_u16() {
		429 => Transient::RateLimited { retry_after },
		503 => Transient::Unavailable { retry_after },
		status @ 500..=599 => Transient::ServerError { status },
		status => Transient::UnexpectedStatus { status },
	}
}

#[derive(Deserialize)]
struct ErrorBody {
	error: String,
}

pub(crate) fn classify(
	status: StatusCode,
	body: &[u8],
	retry_after: Option<Duration>,
) -> PushError {
	let error = serde_json::from_slice::<ErrorBody>(body)
		.map(|ErrorBody { error }| error)
		.unwrap_or_default();
	match (status.as_u16(), error.as_str()) {
		(400, _) => PushError::Request(RequestFault::Malformed),
		(403, _) => PushError::CredentialRejected,
		(404 | 410, _) => PushError::Gone,
		(409, "exists") => PushError::Conflict(Conflict::Exists),
		(409, "destination-full") => {
			PushError::Conflict(Conflict::DestinationFull)
		}
		(413, _) => PushError::Request(RequestFault::TooLarge),
		(422, "destination") => PushError::DestinationRejected,
		(408 | 429 | 500..=599, _) => transient(status, retry_after).into(),
		(status @ 400..=499, _) => {
			PushError::Request(RequestFault::Unexpected { status })
		}
		_ => transient(status, retry_after).into(),
	}
}

#[cfg(test)]
mod tests;
