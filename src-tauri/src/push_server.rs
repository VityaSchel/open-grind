use serde::Serialize;
use tauri::Url;

pub struct PushServer {
	pub url: &'static str,
}

// WARNING: a push server reads every Grindr notification in plaintext: who
// wrote, what they wrote, every tap. A build that points this anywhere else
// trusts whoever runs that server with all of it.
pub const PUSH_SERVER: PushServer = PushServer {
	url: "https://push.opengrind.org",
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PushServerLinks {
	pub host: String,
	pub privacy_policy: String,
}

impl PushServer {
	pub fn links(&self) -> PushServerLinks {
		let root = self.url.trim_end_matches('/');
		PushServerLinks {
			host: Url::parse(root)
				.ok()
				.and_then(|url| url.host_str().map(str::to_owned))
				.unwrap_or_else(|| root.to_owned()),
			privacy_policy: format!("{root}/privacy"),
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_official_server_names_its_host_and_privacy_policy() {
		assert_eq!(
			PUSH_SERVER.links(),
			PushServerLinks {
				host: "push.opengrind.org".to_owned(),
				privacy_policy: "https://push.opengrind.org/privacy".to_owned(),
			}
		);
	}

	#[test]
	fn the_official_server_is_reached_over_https_at_its_root() {
		let url = Url::parse(PUSH_SERVER.url).unwrap();
		assert_eq!(url.scheme(), "https");
		assert_eq!(url.path(), "/");
	}

	#[test]
	fn a_custom_server_shows_its_bare_host_and_keeps_its_path_for_the_policy() {
		let custom = PushServer {
			url: "https://relay.example.net:8443/push/",
		};
		assert_eq!(
			custom.links(),
			PushServerLinks {
				host: "relay.example.net".to_owned(),
				privacy_policy: "https://relay.example.net:8443/push/privacy"
					.to_owned(),
			}
		);
	}

	#[test]
	fn the_frontend_reads_the_links_by_their_camel_case_names() {
		assert_eq!(
			serde_json::to_value(PUSH_SERVER.links()).unwrap(),
			serde_json::json!({
				"host": "push.opengrind.org",
				"privacyPolicy": "https://push.opengrind.org/privacy",
			})
		);
	}
}
