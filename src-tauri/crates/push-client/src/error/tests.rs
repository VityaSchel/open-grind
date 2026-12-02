use std::time::Duration;

use http::StatusCode;

use relay_protocol::Stop;

use super::{
	classify, Claim, Conflict, GateFailure, PushError, RequestFault, Transient,
	VerificationFailure,
};

fn status(code: u16) -> StatusCode {
	StatusCode::from_u16(code).unwrap()
}

fn classified(code: u16, body: &str) -> PushError {
	classify(status(code), body.as_bytes(), None)
}

#[test]
fn credential_failures_are_never_retried() {
	assert_eq!(
		classified(403, r#"{"error":"credential"}"#),
		PushError::CredentialRejected
	);
}

#[test]
fn a_missing_record_is_gone() {
	assert_eq!(classified(404, r#"{"error":"gone"}"#), PushError::Gone);
	assert_eq!(classified(410, ""), PushError::Gone);
}

#[test]
fn request_faults_are_named_by_status() {
	assert_eq!(
		classified(400, r#"{"error":"request"}"#),
		PushError::Request(RequestFault::Malformed)
	);
	assert_eq!(
		classified(413, r#"{"error":"request"}"#),
		PushError::Request(RequestFault::TooLarge)
	);
	assert_eq!(
		classified(405, ""),
		PushError::Request(RequestFault::Unexpected { status: 405 })
	);
}

#[test]
fn conflicts_are_told_apart_by_their_error_body() {
	assert_eq!(
		classified(409, r#"{"error":"exists"}"#),
		PushError::Conflict(Conflict::Exists)
	);
	assert_eq!(
		classified(409, r#"{"error":"destination-full"}"#),
		PushError::Conflict(Conflict::DestinationFull)
	);
	assert_eq!(
		classified(409, ""),
		PushError::Request(RequestFault::Unexpected { status: 409 })
	);
}

#[test]
fn a_refused_destination_is_its_own_class() {
	assert_eq!(
		classified(422, r#"{"error":"destination"}"#),
		PushError::DestinationRejected
	);
	assert_eq!(
		classified(422, "{}"),
		PushError::Request(RequestFault::Unexpected { status: 422 })
	);
}

#[test]
fn rate_limits_and_outages_are_transient_and_keep_retry_after() {
	let wait = Some(Duration::from_secs(10));
	assert_eq!(
		classify(status(429), br#"{"error":"rate"}"#, wait),
		PushError::Transient(Transient::RateLimited { retry_after: wait })
	);
	assert_eq!(
		classify(status(503), br#"{"error":"unavailable"}"#, wait),
		PushError::Transient(Transient::Unavailable { retry_after: wait })
	);
	assert_eq!(
		classified(500, ""),
		PushError::Transient(Transient::ServerError { status: 500 })
	);
	assert_eq!(
		classified(502, "<html>"),
		PushError::Transient(Transient::ServerError { status: 502 })
	);
	assert_eq!(
		classified(408, ""),
		PushError::Transient(Transient::UnexpectedStatus { status: 408 })
	);
	assert_eq!(
		classified(302, ""),
		PushError::Transient(Transient::UnexpectedStatus { status: 302 })
	);
}

#[test]
fn an_unproven_server_cannot_set_a_retry_time() {
	let wait = Some(Duration::from_secs(10));
	assert_eq!(
		Transient::RateLimited { retry_after: wait }.without_retry_after(),
		Transient::RateLimited { retry_after: None }
	);
	assert_eq!(
		Transient::Unavailable { retry_after: wait }.without_retry_after(),
		Transient::Unavailable { retry_after: None }
	);
	for other in [
		Transient::Network,
		Transient::Timeout,
		Transient::ServerError { status: 500 },
	] {
		assert_eq!(other.without_retry_after(), other);
	}
}

#[test]
fn no_server_answer_is_ever_a_verification_failure() {
	for code in 100..=599 {
		let Ok(code) = StatusCode::from_u16(code) else {
			continue;
		};
		for body in ["", "{}", r#"{"error":"unverified"}"#, "<html>"] {
			assert!(
				!matches!(
					classify(code, body.as_bytes(), None),
					PushError::Verification(_)
				),
				"{code} {body}"
			);
		}
	}
}

#[test]
fn errors_carry_no_server_text() {
	let echoed = r#"{"error":"request","auth":"BTBZMqHH6r4Tts7J_aSIgg","to":"https://up.example/abc"}"#;
	for code in [400, 403, 404, 409, 413, 422, 429, 500] {
		let shown = format!(
			"{:?} {}",
			classified(code, echoed),
			classified(code, echoed)
		);
		assert!(!shown.contains("BTBZ"), "{shown}");
		assert!(!shown.contains("up.example"), "{shown}");
	}
	assert_eq!(
		PushError::from(VerificationFailure::KeysMismatch).to_string(),
		"Verification(KeysMismatch)"
	);
}

#[test]
fn a_verification_failure_at_any_call_fires_the_kill_switch_and_an_unapproved_image_the_update_prompt(
) {
	for failure in [
		VerificationFailure::Claim(Claim::ImageDigest),
		VerificationFailure::KeysBinding,
		VerificationFailure::KeysMismatch,
	] {
		assert_eq!(
			PushError::Verification(failure).stop(),
			Some(Stop::Unverified)
		);
	}
	let outdated =
		PushError::Verification(VerificationFailure::DigestNotAllowed);
	assert_eq!(outdated.stop(), Some(Stop::Outdated));
	assert!(outdated.stop().is_some_and(Stop::prompts_update));
	for answer in [
		PushError::Transient(Transient::Network),
		PushError::Transient(Transient::Gate(GateFailure::Signature)),
		PushError::Gone,
		PushError::CredentialRejected,
		PushError::DestinationRejected,
		PushError::Request(RequestFault::Malformed),
		PushError::Conflict(Conflict::Exists),
	] {
		assert_eq!(answer.stop(), None, "{answer:?}");
	}
}

#[test]
fn no_transient_failure_or_attestation_gate_failure_asks_for_the_kill_switch() {
	let gate_failures = [
		GateFailure::Malformed,
		GateFailure::Algorithm,
		GateFailure::CertificateChain,
		GateFailure::AttestationRoot,
		GateFailure::Signature,
		GateFailure::Expired,
		GateFailure::NotYetValid,
		GateFailure::IssuedAt,
		GateFailure::BeforeFloor,
		GateFailure::Audience,
		GateFailure::ProjectId,
		GateFailure::TlsBinding,
	];
	let transients = [
		Transient::Network,
		Transient::Timeout,
		Transient::Tls,
		Transient::RateLimited { retry_after: None },
		Transient::RateLimited {
			retry_after: Some(Duration::from_secs(30)),
		},
		Transient::Unavailable { retry_after: None },
		Transient::ServerError { status: 502 },
		Transient::UnexpectedStatus { status: 418 },
		Transient::MalformedResponse,
	]
	.into_iter()
	.chain(gate_failures.map(Transient::Gate));
	for transient in transients {
		assert_eq!(
			PushError::Transient(transient).stop(),
			None,
			"{transient:?}"
		);
	}
}

#[test]
fn a_server_without_stable_pauses_without_asking_for_the_kill_switch() {
	assert_eq!(PushError::Paused.stop(), None);
}
