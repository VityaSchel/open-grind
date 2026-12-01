mod aac;
mod adts;
mod capture;
pub(crate) mod commands;
mod encoding;
#[cfg(any(target_os = "android", target_os = "ios", target_os = "macos"))]
pub(crate) mod hidden;
mod loudness;
pub(crate) mod page;
pub(crate) mod page_microphone;
mod recorder;
mod session;
pub(crate) mod setup;
mod supervisor;
#[cfg(test)]
pub(crate) mod test_support;
mod upload;

use std::sync::Arc;

use serde::Serialize;

#[cfg(target_os = "android")]
pub(crate) use capture::android;
pub(crate) use recorder::VoiceRecorder;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[repr(u8)]
pub(crate) enum EndReason {
	DeviceLost,
	Interrupted,
	Silenced,
	Hidden,
	SignedOut,
	Unresponsive,
	Closed,
	Failed,
}

impl EndReason {
	const ALL: [EndReason; 8] = [
		EndReason::DeviceLost,
		EndReason::Interrupted,
		EndReason::Silenced,
		EndReason::Hidden,
		EndReason::SignedOut,
		EndReason::Unresponsive,
		EndReason::Closed,
		EndReason::Failed,
	];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum VoiceEvent {
	Ping,
	Level { rms: u16 },
	Limit,
	Ended { reason: EndReason },
}

type Events = Arc<dyn Fn(VoiceEvent) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Standing {
	Recording,
	Full,
	Over,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Refusal {
	PermissionGranted,
	PermissionDeclined,
	PermissionBlocked,
	NoMicrophone,
	Muted,
	Busy,
	Hidden,
	Canceled,
	SignedOut,
	Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum StartOutcome {
	Ready,
	Refused { reason: Refusal },
}

impl From<Refusal> for StartOutcome {
	fn from(reason: Refusal) -> Self {
		StartOutcome::Refused { reason }
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Finished {
	pub duration_ms: u64,
}

#[cfg(test)]
mod tests {
	use serde_json::json;

	use super::*;

	#[test]
	fn the_page_reads_every_refusal_by_name() {
		for (reason, name) in [
			(Refusal::PermissionGranted, "permissionGranted"),
			(Refusal::PermissionDeclined, "permissionDeclined"),
			(Refusal::PermissionBlocked, "permissionBlocked"),
			(Refusal::NoMicrophone, "noMicrophone"),
			(Refusal::Muted, "muted"),
			(Refusal::Busy, "busy"),
			(Refusal::Hidden, "hidden"),
			(Refusal::Canceled, "canceled"),
			(Refusal::SignedOut, "signedOut"),
			(Refusal::Failed, "failed"),
		] {
			assert_eq!(
				serde_json::to_value(StartOutcome::from(reason)).unwrap(),
				json!({ "kind": "refused", "reason": name })
			);
		}
		assert_eq!(
			serde_json::to_value(StartOutcome::Ready).unwrap(),
			json!({ "kind": "ready" })
		);
	}

	#[test]
	fn the_page_reads_every_event_by_name() {
		let names = [
			"deviceLost",
			"interrupted",
			"silenced",
			"hidden",
			"signedOut",
			"unresponsive",
			"closed",
			"failed",
		];
		for (reason, name) in EndReason::ALL.into_iter().zip(names) {
			assert_eq!(
				serde_json::to_value(VoiceEvent::Ended { reason }).unwrap(),
				json!({ "type": "ended", "reason": name })
			);
		}
		assert_eq!(
			serde_json::to_value(VoiceEvent::Ping).unwrap(),
			json!({ "type": "ping" })
		);
		assert_eq!(
			serde_json::to_value(VoiceEvent::Level { rms: 1234 }).unwrap(),
			json!({ "type": "level", "rms": 1234 })
		);
		assert_eq!(
			serde_json::to_value(VoiceEvent::Limit).unwrap(),
			json!({ "type": "limit" })
		);
	}

	#[test]
	fn the_page_reads_the_duration_in_milliseconds() {
		assert_eq!(
			serde_json::to_value(Finished { duration_ms: 1_234 }).unwrap(),
			json!({ "durationMs": 1_234 })
		);
	}

	#[test]
	fn the_page_is_told_how_the_recording_stands() {
		for (standing, name) in [
			(Standing::Recording, "recording"),
			(Standing::Full, "full"),
			(Standing::Over, "over"),
		] {
			assert_eq!(serde_json::to_value(standing).unwrap(), json!(name));
		}
	}
}
