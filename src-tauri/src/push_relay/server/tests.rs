use push_client::{
	Anchors, Answered, Claim, Confirmation, Conflict, CustomAnchors,
	GateFailure, OfficialAnchors, PushError, Registration, RequestFault,
	ServerConfig, ServerKeys, Transient, VapidKey, VerificationFailure,
};
use relay_protocol::RelayKey;
use serde_json::{json, Value};

use super::*;

const RELAY_KEY: &str = "0460fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb67903fe1008b8bc99a41ae9e95628bc64f2f1b20c2d7e9f5177a3c294d4462299";
const OTHER_RELAY_KEY: &str = "04dc7cecff045d94a8b74b34e397899baef9c22554d69132621005aeb8ba473a306396e07f1b9f5eb7bc1aa09437b9abf61646722972a80b187d56e600e96f1248";
const VAPID_KEY: &str = "BGD-1LolWp0xyWHrdMY1bWjASbiSO2H6bOZpYi5g8p-2eQP-EAi4vJmkGunpVii8ZPLxsgwtfp9Rd6PClNRGIpk";
const TOKEN: &str = "fid:APA91bX";

macro_rules! every {
	($failures:ident { $($variant:ident),+ $(,)? }) => {{
		let all = [$($failures::$variant),+];
		for failure in all {
			match failure {
				$($failures::$variant => (),)+
			}
		}
		all
	}};
}

fn every_claim() -> [Claim; 11] {
	every!(Claim {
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
	})
}

fn every_gate_failure() -> [GateFailure; 12] {
	every!(GateFailure {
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
	})
}

fn every_verification_failure() -> Vec<VerificationFailure> {
	let mut failures = vec![
		VerificationFailure::KeysBinding,
		VerificationFailure::DigestNotAllowed,
		VerificationFailure::KeysMismatch,
	];
	failures.extend(every_claim().map(VerificationFailure::Claim));
	failures
}

const fn expected_stop(failure: VerificationFailure) -> ServerOutcome {
	match failure {
		VerificationFailure::DigestNotAllowed => ServerOutcome::Outdated,
		VerificationFailure::Claim(_)
		| VerificationFailure::KeysBinding
		| VerificationFailure::KeysMismatch => ServerOutcome::Unverified,
	}
}

fn keys() -> ServerKeys {
	ServerKeys {
		relay_key: RelayKey::from_hex(RELAY_KEY).unwrap(),
		vapid_key: VapidKey::from_base64url(VAPID_KEY).unwrap(),
	}
}

fn registration(
	outcome: Result<Registration, PushError>,
	keys: Option<ServerKeys>,
) -> Value {
	wire(&registration_reply(Answered { outcome, keys }))
}

fn update(outcome: Result<(), PushError>, keys: Option<ServerKeys>) -> Value {
	wire(&update_reply(Answered { outcome, keys }))
}

fn wire(reply: &ServerReply) -> Value {
	serde_json::from_str(&reply.json()).unwrap()
}

#[test]
fn only_the_official_server_is_attested() {
	let official = ServerConfig {
		url: "https://push.opengrind.org",
		anchors: Anchors::Official(OfficialAnchors {
			attestation_root_sha256: "",
			approved_digests: &[],
			tokens_from: 0,
			project_id: "",
		}),
	};
	let custom = ServerConfig {
		url: "https://push.opengrind.org",
		anchors: Anchors::Custom(CustomAnchors {
			relay_key: RELAY_KEY,
			vapid_key: VAPID_KEY,
			#[cfg(feature = "push-e2e")]
			extra_root: None,
		}),
	};
	assert!(attested(&official));
	assert!(!attested(&custom));
}

#[test]
fn every_outcome_kotlin_tells_apart_has_its_own_code() {
	let outcomes = [
		ServerOutcome::Done,
		ServerOutcome::Retry,
		ServerOutcome::Unverified,
		ServerOutcome::Gone,
		ServerOutcome::CredentialRejected,
		ServerOutcome::DestinationRejected,
		ServerOutcome::DestinationFull,
		ServerOutcome::Exists,
		ServerOutcome::Refused,
		ServerOutcome::KeysChanged,
		ServerOutcome::Outdated,
		ServerOutcome::Paused,
	];
	let codes: std::collections::BTreeSet<i32> =
		outcomes.iter().map(|outcome| outcome.code()).collect();
	assert_eq!(codes.len(), outcomes.len());
}

#[test]
fn every_verification_failure_fires_the_kill_switch() {
	for failure in every_verification_failure() {
		assert_eq!(
			wire(&ServerReply::failed(PushError::Verification(failure))),
			json!({ "outcome": expected_stop(failure).code() }),
			"{failure:?}"
		);
	}
}

#[test]
fn a_token_the_gate_turns_away_is_retried_and_never_fires_the_kill_switch() {
	for failure in every_gate_failure() {
		let reply = wire(&ServerReply::failed(failure.into()));
		assert_eq!(
			reply,
			json!({ "outcome": ServerOutcome::Retry.code() }),
			"{failure:?}"
		);
		for kill_switch in [ServerOutcome::Unverified, ServerOutcome::Outdated]
		{
			assert_ne!(reply["outcome"], kill_switch.code(), "{failure:?}");
		}
	}
}

#[test]
fn only_a_verification_failure_reaches_kotlin_as_unverified() {
	for error in [
		PushError::Transient(Transient::Network),
		PushError::Transient(Transient::Tls),
		PushError::Transient(Transient::Timeout),
		PushError::Transient(Transient::MalformedResponse),
		PushError::Gone,
		PushError::CredentialRejected,
		PushError::Request(RequestFault::Malformed),
	] {
		for kill_switch in [ServerOutcome::Unverified, ServerOutcome::Outdated]
		{
			assert_ne!(
				ServerReply::failed(error).outcome,
				kill_switch.code(),
				"{error:?} would fire the kill switch"
			);
		}
	}
}

#[test]
fn a_server_without_stable_reaches_kotlin_as_paused_and_never_fires_the_kill_switch(
) {
	let reply = wire(&ServerReply::failed(PushError::Paused));
	assert_eq!(reply, json!({ "outcome": ServerOutcome::Paused.code() }));
	for other in [
		ServerOutcome::Unverified,
		ServerOutcome::Outdated,
		ServerOutcome::Retry,
	] {
		assert_ne!(reply["outcome"], other.code(), "{other:?}");
	}
}

#[test]
fn a_server_image_this_build_does_not_approve_reaches_kotlin_as_outdated() {
	assert_eq!(
		wire(&ServerReply::failed(PushError::Verification(
			VerificationFailure::DigestNotAllowed
		))),
		json!({ "outcome": ServerOutcome::Outdated.code() })
	);
}

#[test]
fn every_transient_failure_is_retried_and_carries_the_server_wait() {
	assert_eq!(
		wire(&ServerReply::failed(PushError::Transient(
			Transient::Unavailable {
				retry_after: Some(Duration::from_secs(10)),
			}
		))),
		json!({ "outcome": 1, "retryAfterMs": 10_000 })
	);
	assert_eq!(
		wire(&ServerReply::failed(PushError::Transient(
			Transient::RateLimited {
				retry_after: Some(Duration::from_millis(1500)),
			}
		))),
		json!({ "outcome": 1, "retryAfterMs": 1500 })
	);
	for transient in [
		Transient::Network,
		Transient::Timeout,
		Transient::Tls,
		Transient::Unavailable { retry_after: None },
		Transient::ServerError { status: 502 },
		Transient::UnexpectedStatus { status: 302 },
		Transient::MalformedResponse,
	] {
		assert_eq!(
			wire(&ServerReply::failed(PushError::Transient(transient))),
			json!({ "outcome": 1 }),
			"{transient:?}"
		);
	}
}

#[test]
fn every_refusal_the_setup_and_ledger_act_on_has_its_own_outcome() {
	for (error, expected) in [
		(PushError::Gone, ServerOutcome::Gone),
		(
			PushError::CredentialRejected,
			ServerOutcome::CredentialRejected,
		),
		(
			PushError::DestinationRejected,
			ServerOutcome::DestinationRejected,
		),
		(
			PushError::Conflict(Conflict::DestinationFull),
			ServerOutcome::DestinationFull,
		),
		(PushError::Conflict(Conflict::Exists), ServerOutcome::Exists),
		(
			PushError::Request(RequestFault::Malformed),
			ServerOutcome::Refused,
		),
		(
			PushError::Request(RequestFault::TooLarge),
			ServerOutcome::Refused,
		),
		(
			PushError::Request(RequestFault::Unexpected { status: 418 }),
			ServerOutcome::Refused,
		),
	] {
		assert_eq!(
			wire(&ServerReply::failed(error)),
			json!({ "outcome": expected.code() }),
			"{error:?}"
		);
	}
}

#[test]
fn the_keys_reach_kotlin_as_hex_and_base64url() {
	assert_eq!(
		wire(&keys_reply(Ok(keys()))),
		json!({ "outcome": 0, "relayKey": RELAY_KEY, "vapidKey": VAPID_KEY })
	);
}

#[test]
fn a_check_passes_only_while_the_server_keeps_the_pinned_relay_key() {
	assert_eq!(
		check_reply(Ok(keys()), &RELAY_KEY.to_ascii_uppercase()).outcome,
		ServerOutcome::Done.code()
	);
	assert_eq!(
		wire(&check_reply(Ok(keys()), OTHER_RELAY_KEY)),
		json!({ "outcome": 9, "relayKey": RELAY_KEY, "vapidKey": VAPID_KEY })
	);
	assert_eq!(
		check_reply(
			Err(PushError::Verification(VerificationFailure::KeysBinding)),
			RELAY_KEY
		)
		.outcome,
		ServerOutcome::Unverified.code()
	);
}

#[test]
fn a_confirmation_hands_over_the_token_or_says_it_is_still_registering() {
	assert_eq!(
		wire(&confirmation_reply(Ok(Confirmation::Token(
			TOKEN.to_owned()
		)))),
		json!({ "outcome": 0, "state": "ready", "fcmToken": TOKEN })
	);
	assert_eq!(
		wire(&confirmation_reply(Ok(Confirmation::Registering))),
		json!({ "outcome": 0, "state": "registering" })
	);
	assert_eq!(
		wire(&confirmation_reply(Err(PushError::Gone))),
		json!({ "outcome": 3 })
	);
}

#[test]
fn a_lookup_names_the_record_state() {
	assert_eq!(
		registration(Ok(Registration::Ready(TOKEN.to_owned())), None),
		json!({ "outcome": 0, "state": "ready", "fcmToken": TOKEN })
	);
	assert_eq!(
		registration(Ok(Registration::Registering), None),
		json!({ "outcome": 0, "state": "registering" })
	);
	assert_eq!(
		registration(Ok(Registration::Rejected), None),
		json!({ "outcome": 0, "state": "rejected" })
	);
}

#[test]
fn an_attested_answer_reaches_kotlin_with_the_keys_it_came_under() {
	let under_its_keys = |mut reply: Value| {
		reply["relayKey"] = json!(RELAY_KEY);
		reply["vapidKey"] = json!(VAPID_KEY);
		reply
	};
	assert_eq!(
		registration(Err(PushError::Gone), Some(keys())),
		under_its_keys(json!({ "outcome": 3 }))
	);
	assert_eq!(
		registration(Ok(Registration::Ready(TOKEN.to_owned())), Some(keys())),
		under_its_keys(
			json!({ "outcome": 0, "state": "ready", "fcmToken": TOKEN })
		)
	);
	assert_eq!(
		update(Ok(()), Some(keys())),
		under_its_keys(json!({ "outcome": 0 }))
	);
	assert_eq!(update(Ok(()), None), json!({ "outcome": 0 }));
}

#[test]
fn a_call_with_nothing_to_return_answers_with_its_outcome_alone() {
	assert_eq!(wire(&done_reply(Ok(()))), json!({ "outcome": 0 }));
	assert_eq!(
		wire(&done_reply(Err(PushError::DestinationRejected))),
		json!({ "outcome": 5 })
	);
}
