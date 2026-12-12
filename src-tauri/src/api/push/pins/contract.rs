use std::collections::BTreeSet;

use super::{BRIDGE, CONTRACT, FCM_REQUEST, PLUGIN, RELAY_CONTRACT, TYPES_TS};
use crate::api::push::{PushError, RelayBreak, RelayStop};
use crate::pin_support::{
	addon_gate_verdicts, assert_rejections_classify_as, kotlin_constant,
	kotlin_package, spaced_match, squashed, MANIFEST,
};

const CONTRACT_FILE: &str = "PushContract.kt";
const RELAY_CONTRACT_FILE: &str = "RelayContract.kt";

const RELAY_BREAK: &str = include_str!(
	"../../../../android-logic/src/main/kotlin/org/opengrind/push/RelayBreak.kt"
);

const RELAY_STOP: &str = include_str!(
	"../../../../android-logic/src/main/kotlin/org/opengrind/push/RelayStop.kt"
);

fn kotlin_integer(source: &str, file: &str, name: &str) -> i64 {
	let start = spaced_match(source, &format!("const val {name} ="))
		.unwrap_or_else(|| panic!("{file} no longer declares {name}"))
		.end;
	let literal: String = source[start..]
		.trim_start()
		.chars()
		.take_while(char::is_ascii_digit)
		.collect();
	literal
		.parse()
		.unwrap_or_else(|_| panic!("{file} {name} is not an integer literal"))
}

fn fcm_markers() -> BTreeSet<&'static str> {
	CONTRACT
		.lines()
		.filter_map(|line| {
			let (name, value) =
				line.trim().strip_prefix("const val ")?.split_once('=')?;
			value.trim().starts_with("\"fcm-").then_some(name.trim())
		})
		.collect()
}

#[test]
fn the_fcm_push_bridge_matches_the_addon_contract() {
	assert!(
		MANIFEST.contains(
			"<uses-permission android:name=\"android.permission.POST_NOTIFICATIONS\" />"
		),
		"without POST_NOTIFICATIONS every push notification is dropped on Android 13 and newer"
	);

	for (constant, published) in [
		("ADDON_PACKAGE", "org.opengrind.fcm"),
		("ACTION_BIND", "org.opengrind.fcm.action.BIND"),
		("EXTRA_NONCE", "org.opengrind.fcm.extra.NONCE"),
		("ACTION_MESSAGE", "org.opengrind.fcm.action.MESSAGE"),
		("ACTION_NEW_TOKEN", "org.opengrind.fcm.action.NEW_TOKEN"),
		("EXTRA_DATA", "org.opengrind.fcm.extra.DATA"),
		("EXTRA_SENT_TIME", "org.opengrind.fcm.extra.SENT_TIME"),
		("EXTRA_TOKEN", "org.opengrind.fcm.extra.TOKEN"),
		("EXTRA_ERROR", "org.opengrind.fcm.extra.ERROR"),
		("EXTRA_ERROR_DETAIL", "org.opengrind.fcm.extra.ERROR_DETAIL"),
	] {
		assert_eq!(
			kotlin_constant(CONTRACT, CONTRACT_FILE, constant),
			published,
			"{CONTRACT_FILE} {constant} drifted from the add-on's published contract"
		);
	}

	for constant in ["ACTION_MESSAGE", "ACTION_NEW_TOKEN"] {
		let action = kotlin_constant(CONTRACT, CONTRACT_FILE, constant);
		assert!(
			MANIFEST.contains(&format!("<action android:name=\"{action}\" />")),
			"PushReceiver has no intent filter for {action}, so the add-on's broadcast is dropped"
		);
	}

	let package = kotlin_package(PLUGIN, "PushPlugin.kt");
	assert!(
		squashed(BRIDGE).contains(&format!(
			"register_android_plugin(\"{package}\",\"PushPlugin\""
		)) && spaced_match(PLUGIN, "class PushPlugin(").is_some(),
		"push/android.rs registers a plugin class that PushPlugin.kt does not declare"
	);
}

#[test]
fn the_messenger_codes_match_the_addon_contract() {
	for (constant, code) in [
		("MSG_GET_TOKEN", 1),
		("MSG_DELETE_TOKEN", 2),
		("MSG_TOKEN", 101),
		("MSG_DELETED", 102),
		("MSG_ERROR", 103),
	] {
		assert_eq!(
			kotlin_integer(CONTRACT, CONTRACT_FILE, constant),
			code,
			"{CONTRACT_FILE} {constant} drifted from the add-on's Messenger contract; the add-on's FcmContractTest pins the same numbers"
		);
	}
}

#[test]
fn every_fcm_rejection_classifies_to_its_reason() {
	let plugin = squashed(PLUGIN);
	for verdict in addon_gate_verdicts()
		.into_iter()
		.filter(|verdict| *verdict != "Launch")
	{
		let constant = match verdict {
			"Unavailable" => "ERROR_UNAVAILABLE",
			"Disabled" => "ERROR_DISABLED",
			"Untrusted" => "ERROR_UNTRUSTED",
			"Hidden" => "ERROR_HIDDEN",
			"TurnedOff" => "ERROR_TURNED_OFF",
			"Outdated" => "ERROR_OUTDATED",
			unknown => {
				panic!("AddonGate.Verdict.{unknown} has no FCM add-on reason")
			}
		};
		assert!(
			plugin.contains(&format!(
				"AddonGate.Verdict.{verdict}->invoke.reject(PushContract.{constant})"
			)),
			"PushPlugin.kt no longer rejects {verdict} with {constant}"
		);
	}

	let request = squashed(FCM_REQUEST);
	for constant in ["ERROR_REFUSED", "ERROR_TIMED_OUT", "ERROR_BLOCKED"] {
		assert!(
			request.contains(&format!(
				"FcmOutcome.Failed(PushContract.{constant},"
			)),
			"FcmRequest.kt never fails with {constant}"
		);
	}
	assert!(
		plugin.contains(
			"isFcmOutcome.Failed->invoke.reject(outcome.marker,outcome.detail)"
		),
		"PushPlugin.kt no longer passes the add-on's error and its detail through"
	);

	let reasons = [
		("ERROR_UNAVAILABLE", PushError::AddonUnavailable),
		("ERROR_DISABLED", PushError::AddonDisabled),
		("ERROR_UNTRUSTED", PushError::AddonUntrusted),
		("ERROR_REFUSED", PushError::AddonRefused),
		("ERROR_TIMED_OUT", PushError::TimedOut),
		("ERROR_OUTDATED", PushError::AddonOutdated),
		("ERROR_HIDDEN", PushError::AddonHidden),
		("ERROR_TURNED_OFF", PushError::AddonTurnedOff),
		("ERROR_BLOCKED", PushError::AddonBlocked),
	];
	assert_eq!(
		fcm_markers(),
		reasons.iter().map(|(constant, _)| *constant).collect(),
		"{CONTRACT_FILE} declares an fcm-* marker this pin does not classify"
	);
	for (constant, expected) in reasons {
		let marker = kotlin_constant(CONTRACT, CONTRACT_FILE, constant);
		let classified = PushError::from_rejection(Some(marker), None);
		assert_ne!(
			classified,
			PushError::Failed,
			"{CONTRACT_FILE} {constant} = {marker} falls through to a generic failure"
		);
		assert_eq!(
			classified, expected,
			"{CONTRACT_FILE} {constant} = {marker} is not classified as {expected:?}"
		);
	}

	assert_rejections_classify_as("push/android.rs", BRIDGE, "PushError");
}

fn relay_markers() -> BTreeSet<&'static str> {
	RELAY_CONTRACT
		.lines()
		.filter_map(|line| {
			let (name, value) =
				line.trim().strip_prefix("const val ")?.split_once('=')?;
			let name = name.trim();
			(name.starts_with("ERROR_") && value.trim().starts_with('"'))
				.then_some(name)
		})
		.collect()
}

#[test]
fn every_fast_mode_rejection_classifies_to_its_reason() {
	let reasons = [
		("ERROR_FAST_UNCONFIGURED", PushError::FastUnconfigured),
		("ERROR_NO_DISTRIBUTOR", PushError::RelayNoDistributor),
		(
			"ERROR_DISTRIBUTOR_UNAVAILABLE",
			PushError::RelayDistributorUnavailable,
		),
		("ERROR_ACTION_REQUIRED", PushError::RelayActionRequired),
		("ERROR_VAPID_REQUIRED", PushError::RelayVapidRequired),
		("ERROR_NETWORK", PushError::RelayNetwork),
		(
			"ERROR_REGISTRATION_FAILED",
			PushError::RelayRegistrationFailed,
		),
		("ERROR_TIMED_OUT", PushError::RelayTimedOut),
		("ERROR_CANCELLED", PushError::RelayCancelled),
		("ERROR_SETUP_LOST", PushError::RelaySetupLost),
		("ERROR_UNPAIRED", PushError::RelayUnpaired),
		(
			"ERROR_REGISTER_FAILED",
			PushError::RelayRegisterFailed(None),
		),
		("ERROR_ACCOUNT_CHANGED", PushError::RelayAccountChanged),
		(
			"ERROR_SERVER_UNAVAILABLE",
			PushError::RelayServerUnavailable,
		),
		("ERROR_SERVER_UNVERIFIED", PushError::RelayServerUnverified),
		("ERROR_SERVER_OUTDATED", PushError::RelayServerOutdated),
		("ERROR_SERVER_REFUSED", PushError::RelayServerRefused),
		(
			"ERROR_DESTINATION_REJECTED",
			PushError::RelayDestinationRejected,
		),
		("ERROR_DESTINATION_FULL", PushError::RelayDestinationFull),
		("ERROR_ENROLLMENT_EXISTS", PushError::RelayEnrollmentExists),
	];
	assert_eq!(
		relay_markers(),
		reasons.iter().map(|(constant, _)| *constant).collect(),
		"{RELAY_CONTRACT_FILE} declares an ERROR_ marker this pin does not classify"
	);
	let types = squashed(TYPES_TS);
	let parsed_reasons: BTreeSet<String> = types
		.split_once("exportconstpushErrorSchema=z.object({reason:z.enum([")
		.and_then(|(_, rest)| rest.split_once("])"))
		.expect(
			"types.ts no longer declares pushErrorSchema's reason as a z.enum",
		)
		.0
		.split(',')
		.filter(|reason| !reason.is_empty())
		.map(|reason| reason.trim_matches('"').to_owned())
		.collect();
	for (constant, expected) in reasons {
		let marker =
			kotlin_constant(RELAY_CONTRACT, RELAY_CONTRACT_FILE, constant);
		let classified = PushError::from_rejection(Some(marker), None);
		assert_eq!(
			classified, expected,
			"{RELAY_CONTRACT_FILE} {constant} = {marker} is not classified as {expected:?}"
		);
		let reason = serde_json::to_value(&expected).unwrap()["reason"]
			.as_str()
			.map(str::to_owned)
			.expect("a PushError serializes with its reason");
		assert!(
			parsed_reasons.contains(&reason),
			"pushErrorSchema in types.ts has no {reason}, so the frontend would read {expected:?} as a generic failure"
		);
	}
}

#[test]
fn every_break_android_reports_decodes_to_a_relay_break() {
	let kotlin: BTreeSet<&str> = RELAY_BREAK
		.split("(\"")
		.skip(1)
		.filter_map(|rest| rest.split('"').next())
		.collect();
	let rust: BTreeSet<String> = RelayBreak::ALL
		.iter()
		.map(|reason| {
			serde_json::to_value(reason)
				.unwrap()
				.as_str()
				.unwrap()
				.to_owned()
		})
		.collect();
	assert_eq!(
		kotlin,
		rust.iter().map(String::as_str).collect(),
		"RelayBreak.kt reports other breaks than RelayBreak in push/mod.rs decodes, so relay_status would fail on one"
	);
}

#[test]
fn every_stop_android_reports_decodes_and_reaches_the_frontend() {
	let kotlin: BTreeSet<&str> = RELAY_STOP
		.split("(\"")
		.skip(1)
		.filter_map(|rest| rest.split('"').next())
		.collect();
	let rust: Vec<String> = RelayStop::ALL
		.iter()
		.map(|stop| {
			serde_json::to_value(stop)
				.unwrap()
				.as_str()
				.unwrap()
				.to_owned()
		})
		.collect();
	assert_eq!(
		kotlin,
		rust.iter().map(String::as_str).collect(),
		"RelayStop.kt reports other stops than RelayStop in push/mod.rs decodes, so relay_maintain would fail on one"
	);
	let types = squashed(TYPES_TS);
	let listed: BTreeSet<&str> = types
		.split_once("exportconstrelayStopSchema=z.enum([")
		.and_then(|(_, rest)| rest.split_once("])"))
		.expect("types.ts no longer declares relayStopSchema as a z.enum")
		.0
		.split(',')
		.filter(|stop| !stop.is_empty())
		.map(|stop| stop.trim_matches('"'))
		.collect();
	assert_eq!(
		listed,
		rust.iter().map(String::as_str).collect(),
		"relayStopSchema in types.ts does not list {rust:?}, so the frontend would drop the stop reason"
	);
}
