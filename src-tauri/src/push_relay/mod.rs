#[cfg(target_os = "android")]
mod android;
#[cfg(test)]
mod app_runtime;
mod guard;
#[cfg(test)]
mod pins;
mod server;

use std::fmt::Display;

use grindr::GrindrClient;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
	Done,
	Retry,
	Refused,
}

impl Outcome {
	const fn code(self) -> i32 {
		match self {
			Self::Done => 0,
			Self::Retry => 1,
			Self::Refused => 2,
		}
	}
}

enum Lookup<Client> {
	Found(Client),
	SignedOut,
	Unreadable,
}

impl<Client> Lookup<Client> {
	fn stored<ReadError: Display, BuildError: Display>(
		credentials: Result<Option<grindr::Credentials>, ReadError>,
		build: impl FnOnce(grindr::Credentials) -> Result<Client, BuildError>,
	) -> Self {
		match credentials {
			Ok(Some(credentials)) => match build(credentials) {
				Ok(client) => Self::Found(client),
				Err(e) => {
					tracing::warn!("[relay] no client: {e}");
					Self::Unreadable
				}
			},
			Ok(None) => Self::SignedOut,
			Err(e) => {
				tracing::warn!("[relay] the stored session is unreadable: {e}");
				Self::Unreadable
			}
		}
	}
}

impl Lookup<GrindrClient> {
	fn admitted(self, profile_id: &str) -> Result<GrindrClient, Outcome> {
		match self {
			Self::Found(client) => {
				let paired = signed_in_as(
					client.session_receiver().borrow().as_ref(),
					profile_id,
				);
				paired.then_some(client).ok_or(Outcome::Refused)
			}
			Self::SignedOut => Err(Outcome::Refused),
			Self::Unreadable => Err(Outcome::Retry),
		}
	}
}

fn signed_in_as(session: Option<&grindr::Session>, profile_id: &str) -> bool {
	!profile_id.is_empty()
		&& session.and_then(|session| session.credentials.profile_id.as_deref())
			== Some(profile_id)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn credentials(profile_id: Option<&str>) -> grindr::Credentials {
		grindr::Credentials {
			email: "user@example.com".to_owned(),
			profile_id: profile_id.map(str::to_owned),
			auth_token: "auth-token".to_owned(),
			kind: grindr::SessionKind::Email,
			third_party_user_id: None,
		}
	}

	fn session(profile_id: Option<&str>) -> grindr::Session {
		grindr::Session {
			credentials: credentials(profile_id),
			token: None,
		}
	}

	fn built(
		credentials: grindr::Credentials,
	) -> Result<GrindrClient, grindr::GrindrError> {
		GrindrClient::new(
			grindr::DeviceInfo::generate(),
			Some(grindr::Session {
				credentials,
				token: None,
			}),
		)
	}

	fn never_built(
		_credentials: grindr::Credentials,
	) -> Result<GrindrClient, String> {
		panic!("a client was built without a stored session")
	}

	#[test]
	fn the_result_codes_are_the_ones_relay_grindr_reads() {
		assert_eq!(Outcome::Done.code(), 0);
		assert_eq!(Outcome::Retry.code(), 1);
		assert_eq!(Outcome::Refused.code(), 2);
	}

	#[test]
	fn only_the_paired_profile_may_register_or_unregister() {
		let signed_in = session(Some("42"));
		assert!(signed_in_as(Some(&signed_in), "42"));
		assert!(!signed_in_as(Some(&signed_in), "43"));
		assert!(!signed_in_as(Some(&signed_in), ""));
		assert!(!signed_in_as(Some(&session(None)), "42"));
		assert!(!signed_in_as(Some(&session(Some(""))), ""));
		assert!(!signed_in_as(None, "42"));
	}

	#[test]
	fn a_session_the_store_cannot_read_is_retried_rather_than_unpaired() {
		let lookup = Lookup::stored(Err("the keystore is busy"), never_built);
		assert_eq!(lookup.admitted("42").err(), Some(Outcome::Retry));
	}

	#[test]
	fn a_client_that_cannot_be_built_is_retried_rather_than_unpaired() {
		let lookup = Lookup::stored(
			Ok::<_, String>(Some(credentials(Some("42")))),
			|_| Err::<GrindrClient, _>("no TLS backend"),
		);
		assert_eq!(lookup.admitted("42").err(), Some(Outcome::Retry));
	}

	#[test]
	fn only_a_store_that_holds_no_session_counts_as_signed_out() {
		let lookup = Lookup::stored(Ok::<_, String>(None), never_built);
		assert_eq!(lookup.admitted("42").err(), Some(Outcome::Refused));
	}

	#[test]
	fn a_stored_session_is_used_only_for_the_paired_profile() {
		let paired = Lookup::stored(
			Ok::<_, String>(Some(credentials(Some("42")))),
			built,
		);
		assert!(paired.admitted("42").is_ok());
		let other = Lookup::stored(
			Ok::<_, String>(Some(credentials(Some("43")))),
			built,
		);
		assert_eq!(other.admitted("42").err(), Some(Outcome::Refused));
	}

	#[test]
	fn a_running_client_is_used_only_while_signed_in_as_the_paired_profile() {
		let signed_out =
			GrindrClient::new(grindr::DeviceInfo::generate(), None).unwrap();
		assert_eq!(
			Lookup::Found(signed_out).admitted("42").err(),
			Some(Outcome::Refused)
		);
		let signed_in = built(credentials(Some("42"))).unwrap();
		assert!(Lookup::Found(signed_in.clone()).admitted("42").is_ok());
		assert_eq!(
			Lookup::Found(signed_in).admitted("43").err(),
			Some(Outcome::Refused)
		);
	}
}
