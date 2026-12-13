#[cfg(feature = "push-e2e")]
use push_client::CustomAnchors;
#[cfg(not(feature = "push-e2e"))]
use push_client::OfficialAnchors;
use push_client::{Anchors, ServerConfig};
use serde::Serialize;
use tauri::Url;

#[cfg(not(feature = "push-e2e"))]
const CONFIDENTIAL_SPACE_ROOT_SHA256: &str =
	"148b293821bb0c6a317f413c8ba475814091cb22d49b9e3c94198db8e8f86c39";

#[cfg(not(feature = "push-e2e"))]
const PROJECT_ID: &str = "opengrind-push";

#[cfg(not(feature = "push-e2e"))]
const TOKENS_FROM: i64 = 1_795_392_000;

const OFFICIAL_PRIVACY_POLICY: &str =
	"https://opengrind.org/privacy#push-opengrind-org";

// WARNING: a push server reads every Grindr notification in plaintext: who
// wrote, what they wrote, every tap. A build that points this anywhere else
// trusts whoever runs that server with all of it.
#[cfg(not(feature = "push-e2e"))]
pub const PUSH_SERVER: ServerConfig<'static> = ServerConfig {
	url: "https://push.opengrind.org",
	anchors: Anchors::Official(OfficialAnchors {
		attestation_root_sha256: CONFIDENTIAL_SPACE_ROOT_SHA256,
		approved_digests: &["sha256:34a4bce0073085233cd4c76ec22f2c27f4013bc9a2e8b6f613d389bed11fb6cd"],
		tokens_from: TOKENS_FROM,
		project_id: PROJECT_ID,
	}),
};

#[cfg(feature = "push-e2e")]
pub const PUSH_SERVER: ServerConfig<'static> = ServerConfig {
	url: env!("OG_PUSH_E2E_URL"),
	anchors: Anchors::Custom(CustomAnchors {
		relay_key: env!("OG_PUSH_E2E_RELAY_KEY"),
		vapid_key: env!("OG_PUSH_E2E_VAPID_KEY"),
		extra_root: Some(include_bytes!(env!("OG_PUSH_E2E_ROOT"))),
	}),
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PushServerLinks {
	pub host: String,
	pub official: bool,
	pub privacy_policy: Option<String>,
}

pub fn links(server: &ServerConfig<'_>) -> PushServerLinks {
	let root = server.url.trim_end_matches('/');
	let host = Url::parse(root)
		.ok()
		.and_then(|url| url.host_str().map(str::to_owned))
		.unwrap_or_else(|| root.to_owned());
	match server.anchors {
		Anchors::Official(_) => PushServerLinks {
			host,
			official: true,
			privacy_policy: Some(OFFICIAL_PRIVACY_POLICY.to_owned()),
		},
		Anchors::Custom(_) => PushServerLinks {
			host,
			official: false,
			privacy_policy: None,
		},
	}
}

#[cfg(test)]
mod tests {
	#[cfg(not(feature = "push-e2e"))]
	use std::time::{SystemTime, UNIX_EPOCH};

	use push_client::{CustomAnchors, PushClient};

	use super::*;

	fn custom(url: &str) -> ServerConfig<'_> {
		ServerConfig {
			url,
			anchors: Anchors::Custom(CustomAnchors {
				relay_key: "",
				vapid_key: "",
				#[cfg(feature = "push-e2e")]
				extra_root: None,
			}),
		}
	}

	#[cfg(not(feature = "push-e2e"))]
	#[test]
	fn the_official_server_names_its_host_and_its_part_of_our_privacy_policy() {
		assert_eq!(
			links(&PUSH_SERVER),
			PushServerLinks {
				host: "push.opengrind.org".to_owned(),
				official: true,
				privacy_policy: Some(
					"https://opengrind.org/privacy#push-opengrind-org"
						.to_owned()
				),
			}
		);
	}

	#[cfg(not(feature = "push-e2e"))]
	#[test]
	fn the_official_server_refuses_tokens_from_before_its_launch() {
		let Anchors::Official(anchors) = PUSH_SERVER.anchors else {
			panic!("the release build trusts a custom server");
		};
		let now = SystemTime::now()
			.duration_since(UNIX_EPOCH)
			.unwrap()
			.as_secs();
		let floor = u64::try_from(anchors.tokens_from).unwrap();
		assert!(floor > 0, "any token however old is accepted");
		assert!(floor <= now, "no token is accepted yet");
		assert_eq!(floor, 20_780 * 24 * 60 * 60);
	}

	#[test]
	fn the_official_server_is_reached_over_https_at_its_root() {
		let url = Url::parse(PUSH_SERVER.url).unwrap();
		assert_eq!(url.scheme(), "https");
		assert_eq!(url.path(), "/");
	}

	#[test]
	fn the_compiled_in_server_and_its_anchors_make_a_usable_client() {
		assert!(PushClient::new(&PUSH_SERVER).is_ok());
	}

	#[cfg(feature = "push-e2e")]
	#[test]
	fn the_e2e_build_names_its_own_server_and_links_no_policy() {
		let links = links(&PUSH_SERVER);
		assert!(!links.official);
		assert_eq!(links.privacy_policy, None);
	}

	#[cfg(feature = "push-e2e")]
	#[test]
	fn the_e2e_build_trusts_its_local_ca_on_the_custom_server() {
		let Anchors::Custom(anchors) = PUSH_SERVER.anchors else {
			panic!("the e2e build trusts the official server");
		};
		assert!(anchors.extra_root.is_some_and(|root| !root.is_empty()));
	}

	#[test]
	fn a_custom_server_shows_its_bare_host_and_links_no_privacy_policy() {
		assert_eq!(
			links(&custom("https://relay.example.net:8443/push/")),
			PushServerLinks {
				host: "relay.example.net".to_owned(),
				official: false,
				privacy_policy: None,
			}
		);
	}

	#[test]
	fn the_frontend_reads_a_custom_server_without_a_policy() {
		assert_eq!(
			serde_json::to_value(links(&custom("https://relay.example.net")))
				.unwrap(),
			serde_json::json!({
				"host": "relay.example.net",
				"official": false,
				"privacyPolicy": null,
			})
		);
	}

	#[cfg(not(feature = "push-e2e"))]
	#[test]
	fn the_frontend_reads_the_links_by_their_camel_case_names() {
		assert_eq!(
			serde_json::to_value(links(&PUSH_SERVER)).unwrap(),
			serde_json::json!({
				"host": "push.opengrind.org",
				"official": true,
				"privacyPolicy":
					"https://opengrind.org/privacy#push-opengrind-org",
			})
		);
	}
}
