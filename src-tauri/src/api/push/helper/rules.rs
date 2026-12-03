use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use push_client::{
	Anchors, Credential, PushError, Record, Registration, ServerConfig,
	Transient, VerificationFailure,
};
use push_helper_link::{
	CustomServer, HelperServer, HelperView, LookupAnswer, NotOpened, Route,
};
use relay_protocol::{Enrollment, RelayKey};

use super::HelperState;

const OFFICIAL_BUNDLE_IDENTIFIER: &str = "org.opengrind.app";
pub(super) const REFRESH_TASK: &str = "org.opengrind.app.push-refresh";
const SCHEME_SEPARATOR: &str = "://";
const AUTHORITY_END: [char; 3] = ['/', '?', '#'];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Availability {
	NotApplicable,
	Unavailable,
	Available {
		installed: bool,
		missing: bool,
		view: HelperView,
	},
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Attempt {
	pub(super) opened: bool,
	pub(super) in_front: bool,
	pub(super) installed: bool,
}

pub(super) fn opening(attempt: Attempt) -> Result<(), NotOpened> {
	match attempt {
		Attempt { opened: true, .. } => Ok(()),
		Attempt {
			opened: false,
			in_front: false,
			..
		} => Err(NotOpened::NotInFront),
		Attempt {
			opened: false,
			in_front: true,
			installed: false,
		} => Err(NotOpened::HelperMissing),
		Attempt {
			opened: false,
			in_front: true,
			installed: true,
		} => Err(NotOpened::Declined),
	}
}

pub(super) fn is_self_signed(bundle_identifier: Option<&str>) -> bool {
	bundle_identifier
		.is_some_and(|identifier| identifier != OFFICIAL_BUNDLE_IDENTIFIER)
}

pub(super) fn state_of(availability: Availability) -> HelperState {
	match availability {
		Availability::NotApplicable => HelperState::NotApplicable,
		Availability::Unavailable => HelperState::Unavailable,
		Availability::Available {
			installed: false,
			view: HelperView::Off,
			..
		} => HelperState::NotInstalled,
		Availability::Available {
			installed: false,
			missing: true,
			view: HelperView::Paired | HelperView::PairAgain,
		} => HelperState::Missing,
		Availability::Available { view, .. } => match view {
			HelperView::Off => HelperState::Off,
			HelperView::Pairing => HelperState::Pairing,
			HelperView::Paired => HelperState::Paired,
			HelperView::PairAgain => HelperState::PairAgain,
			HelperView::Stopped => HelperState::Stopped,
			HelperView::Outdated => HelperState::Outdated,
			HelperView::Damaged => HelperState::Damaged,
		},
	}
}

pub(super) fn is_helper_answer(url: &str) -> bool {
	let route = Route::PushHelper;
	url.strip_prefix(route.scheme())
		.and_then(|rest| rest.strip_prefix(SCHEME_SEPARATOR))
		.and_then(|rest| rest.split(AUTHORITY_END).next())
		.is_some_and(|host| host == route.host())
}

pub(super) fn helper_server(server: &ServerConfig<'_>) -> Option<HelperServer> {
	match server.anchors {
		Anchors::Official(_) => Some(HelperServer::Official),
		Anchors::Custom(custom) => {
			let relay_key = RelayKey::from_hex(custom.relay_key)?;
			let vapid_key = URL_SAFE_NO_PAD.decode(custom.vapid_key).ok()?;
			CustomServer::new(server.url, relay_key, &vapid_key)
				.ok()
				.map(HelperServer::Custom)
		}
	}
}

pub(super) fn helper_record(enrollment: Enrollment) -> Option<Record> {
	let Enrollment {
		p256dh, credential, ..
	} = enrollment;
	match credential {
		credential @ Credential::AppKey(_) => {
			Some(Record { p256dh, credential })
		}
		Credential::Auth(_) => None,
	}
}

pub(super) fn lookup_answer(
	looked_up: Result<Registration, PushError>,
) -> LookupAnswer {
	match looked_up {
		Ok(Registration::Ready(token)) => LookupAnswer::Ready(token),
		Ok(Registration::Registering) => LookupAnswer::Registering,
		Ok(Registration::Rejected) => LookupAnswer::Rejected,
		Err(PushError::Gone) => LookupAnswer::Gone,
		Err(PushError::CredentialRejected) => LookupAnswer::CredentialRejected,
		Err(PushError::Verification(VerificationFailure::DigestNotAllowed)) => {
			LookupAnswer::Outdated
		}
		Err(PushError::Verification(
			VerificationFailure::Claim(_)
			| VerificationFailure::KeysBinding
			| VerificationFailure::KeysMismatch,
		)) => LookupAnswer::Verification,
		Err(PushError::Transient(
			Transient::RateLimited { retry_after }
			| Transient::Unavailable { retry_after },
		)) => LookupAnswer::Transient {
			retry_after_seconds: retry_after.and_then(whole_seconds),
		},
		Err(
			PushError::Transient(
				Transient::Network
				| Transient::Timeout
				| Transient::Tls
				| Transient::Gate(_)
				| Transient::ServerError { .. }
				| Transient::UnexpectedStatus { .. }
				| Transient::MalformedResponse,
			)
			| PushError::Paused
			| PushError::DestinationRejected
			| PushError::Request(_)
			| PushError::Conflict(_),
		) => LookupAnswer::Transient {
			retry_after_seconds: None,
		},
	}
}

fn whole_seconds(duration: Duration) -> Option<i64> {
	i64::try_from(duration.as_secs()).ok()
}

#[cfg(test)]
mod tests {
	use push_client::{Claim, Conflict, GateFailure, RequestFault};

	use super::*;

	const TAURI_IOS_CONF: &str =
		include_str!("../../../../tauri.ios.conf.json");
	const INFO_PLIST_SOURCES: [&str; 2] = [
		include_str!("../../../../Info.ios.plist"),
		include_str!("../../../../gen/apple/open-grind_iOS/Info.plist"),
	];

	fn plist_strings<'a>(plist: &'a str, key: &str) -> Vec<&'a str> {
		let Some((_, after)) = plist.split_once(&format!("<key>{key}</key>"))
		else {
			return Vec::new();
		};
		let Some((array, _)) = after
			.trim_start()
			.strip_prefix("<array>")
			.and_then(|array| array.split_once("</array>"))
		else {
			return Vec::new();
		};
		array
			.split("<string>")
			.filter_map(|item| item.split_once("</string>"))
			.map(|(value, _)| value)
			.collect()
	}

	#[test]
	fn both_ios_plist_sources_permit_the_refresh_task_and_app_refresh() {
		for plist in INFO_PLIST_SOURCES {
			assert_eq!(
				plist_strings(plist, "BGTaskSchedulerPermittedIdentifiers"),
				[REFRESH_TASK]
			);
			assert_eq!(plist_strings(plist, "UIBackgroundModes"), ["fetch"]);
		}
	}

	#[test]
	fn both_ios_plist_sources_let_the_app_ask_whether_the_helper_is_there() {
		for plist in INFO_PLIST_SOURCES {
			assert!(plist_strings(plist, "LSApplicationQueriesSchemes")
				.contains(&push_helper_link::HELPER_SCHEME));
		}
	}

	#[test]
	fn the_official_bundle_identifier_is_the_one_the_ios_build_signs() {
		let conf: serde_json::Value =
			serde_json::from_str(TAURI_IOS_CONF).unwrap();
		assert_eq!(conf["identifier"], OFFICIAL_BUNDLE_IDENTIFIER);
	}

	#[test]
	fn only_a_bundle_with_another_identifier_is_self_signed() {
		assert!(!is_self_signed(Some("org.opengrind.app")));
		assert!(is_self_signed(Some("com.example.opengrind")));
		assert!(is_self_signed(Some("org.opengrind.app.sideload")));
		assert!(!is_self_signed(None));
	}

	#[test]
	fn every_view_of_an_available_helper_is_shown_as_its_own_state() {
		for (view, state) in [
			(HelperView::Off, HelperState::Off),
			(HelperView::Pairing, HelperState::Pairing),
			(HelperView::Paired, HelperState::Paired),
			(HelperView::PairAgain, HelperState::PairAgain),
			(HelperView::Stopped, HelperState::Stopped),
			(HelperView::Outdated, HelperState::Outdated),
			(HelperView::Damaged, HelperState::Damaged),
		] {
			assert_eq!(
				state_of(Availability::Available {
					installed: true,
					missing: false,
					view,
				}),
				state
			);
		}
	}

	#[test]
	fn a_missing_helper_shows_as_not_installed_only_while_nothing_is_paired() {
		assert_eq!(
			state_of(Availability::Available {
				installed: false,
				missing: false,
				view: HelperView::Off,
			}),
			HelperState::NotInstalled
		);
		for (view, state) in [
			(HelperView::Pairing, HelperState::Pairing),
			(HelperView::Paired, HelperState::Paired),
			(HelperView::PairAgain, HelperState::PairAgain),
			(HelperView::Stopped, HelperState::Stopped),
			(HelperView::Outdated, HelperState::Outdated),
			(HelperView::Damaged, HelperState::Damaged),
		] {
			assert_eq!(
				state_of(Availability::Available {
					installed: false,
					missing: false,
					view,
				}),
				state
			);
		}
	}

	#[test]
	fn only_a_paired_helper_that_could_not_be_opened_shows_as_missing() {
		for view in [
			HelperView::Off,
			HelperView::Pairing,
			HelperView::Paired,
			HelperView::PairAgain,
			HelperView::Stopped,
			HelperView::Outdated,
			HelperView::Damaged,
		] {
			for installed in [true, false] {
				for missing in [true, false] {
					let shown = state_of(Availability::Available {
						installed,
						missing,
						view,
					});
					let expected = missing
						&& !installed && matches!(
						view,
						HelperView::Paired | HelperView::PairAgain
					);
					assert_eq!(
						shown == HelperState::Missing,
						expected,
						"{view:?} {installed} {missing}"
					);
				}
			}
		}
	}

	#[test]
	fn a_helper_is_missing_only_after_a_failed_open_in_front_and_not_installed()
	{
		for opened in [true, false] {
			for in_front in [true, false] {
				for installed in [true, false] {
					let expected = match (opened, in_front, installed) {
						(true, _, _) => Ok(()),
						(false, false, _) => Err(NotOpened::NotInFront),
						(false, true, false) => Err(NotOpened::HelperMissing),
						(false, true, true) => Err(NotOpened::Declined),
					};
					assert_eq!(
						opening(Attempt {
							opened,
							in_front,
							installed,
						}),
						expected
					);
				}
			}
		}
	}

	#[test]
	fn a_build_without_the_helper_or_its_storage_says_so() {
		assert_eq!(
			state_of(Availability::NotApplicable),
			HelperState::NotApplicable
		);
		assert_eq!(
			state_of(Availability::Unavailable),
			HelperState::Unavailable
		);
	}

	#[test]
	fn only_the_push_helper_host_of_the_app_scheme_is_a_helper_answer() {
		for url in [
			"opengrind://push-helper?v=1&m=AAAA",
			"opengrind://push-helper",
			"opengrind://push-helper/extra?v=1",
			"opengrind://push-helper#fragment",
		] {
			assert!(is_helper_answer(url), "{url} was not routed");
		}
		for url in [
			"opengrind://push?action=inbox",
			"opengrind://push-helpers?v=1",
			"opengrind://push-helpe?v=1",
			"opengrind-notifications://push-helper?v=1",
			"opengrind:push-helper?v=1",
			"https://push-helper?v=1",
			"",
		] {
			assert!(!is_helper_answer(url), "{url} was routed");
		}
	}

	fn enrollment(credential: Credential) -> Enrollment {
		Enrollment {
			to: None,
			p256dh: "BPublicKey".to_owned(),
			credential,
		}
	}

	#[test]
	fn a_helper_enrollment_is_looked_up_with_its_app_key() {
		let record =
			helper_record(enrollment(Credential::AppKey("app-key".to_owned())))
				.unwrap();
		assert_eq!(record.p256dh, "BPublicKey");
		assert!(record.credential == Credential::AppKey("app-key".to_owned()));
	}

	#[test]
	fn an_enrollment_made_with_auth_is_not_the_helpers() {
		assert!(
			helper_record(enrollment(Credential::Auth("auth".to_owned())))
				.is_none()
		);
	}

	#[test]
	fn every_registration_maps_to_its_own_answer() {
		assert_eq!(
			lookup_answer(Ok(Registration::Ready("token".to_owned()))),
			LookupAnswer::Ready("token".to_owned())
		);
		assert_eq!(
			lookup_answer(Ok(Registration::Registering)),
			LookupAnswer::Registering
		);
		assert_eq!(
			lookup_answer(Ok(Registration::Rejected)),
			LookupAnswer::Rejected
		);
	}

	#[test]
	fn a_missing_record_and_a_refused_credential_stay_apart() {
		assert_eq!(lookup_answer(Err(PushError::Gone)), LookupAnswer::Gone);
		assert_eq!(
			lookup_answer(Err(PushError::CredentialRejected)),
			LookupAnswer::CredentialRejected
		);
	}

	#[test]
	fn every_failed_security_check_is_a_verification_answer() {
		for failure in [
			VerificationFailure::Claim(Claim::ImageDigest),
			VerificationFailure::KeysBinding,
			VerificationFailure::KeysMismatch,
		] {
			assert_eq!(
				lookup_answer(Err(PushError::Verification(failure))),
				LookupAnswer::Verification,
				"{failure:?}"
			);
		}
	}

	#[test]
	fn an_image_digest_this_build_does_not_approve_is_an_outdated_answer() {
		assert_eq!(
			lookup_answer(Err(PushError::Verification(
				VerificationFailure::DigestNotAllowed
			))),
			LookupAnswer::Outdated
		);
	}

	#[test]
	fn a_retry_delay_from_the_server_is_kept_in_whole_seconds() {
		for transient in [
			Transient::RateLimited {
				retry_after: Some(Duration::from_millis(120_900)),
			},
			Transient::Unavailable {
				retry_after: Some(Duration::from_secs(120)),
			},
		] {
			assert_eq!(
				lookup_answer(Err(PushError::Transient(transient))),
				LookupAnswer::Transient {
					retry_after_seconds: Some(120),
				}
			);
		}
		for transient in [
			Transient::RateLimited { retry_after: None },
			Transient::Unavailable { retry_after: None },
		] {
			assert_eq!(
				lookup_answer(Err(PushError::Transient(transient))),
				LookupAnswer::Transient {
					retry_after_seconds: None,
				}
			);
		}
	}

	#[test]
	fn every_other_failure_is_transient_without_a_delay() {
		for error in [
			PushError::Transient(Transient::Network),
			PushError::Transient(Transient::Timeout),
			PushError::Transient(Transient::Tls),
			PushError::Transient(Transient::Gate(GateFailure::Expired)),
			PushError::Transient(Transient::ServerError { status: 500 }),
			PushError::Transient(Transient::UnexpectedStatus { status: 302 }),
			PushError::Transient(Transient::MalformedResponse),
			PushError::DestinationRejected,
			PushError::Request(RequestFault::Malformed),
			PushError::Request(RequestFault::TooLarge),
			PushError::Request(RequestFault::Unexpected { status: 418 }),
			PushError::Conflict(Conflict::Exists),
			PushError::Conflict(Conflict::DestinationFull),
		] {
			assert_eq!(
				lookup_answer(Err(error)),
				LookupAnswer::Transient {
					retry_after_seconds: None,
				},
				"{error:?}"
			);
		}
	}
}
