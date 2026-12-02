use push_client::{
	Anchors, ConfigError, OfficialAnchors, PushClient, ServerConfig,
};

fn built(url: &str) -> Result<(), ConfigError> {
	PushClient::new(&ServerConfig {
		url,
		anchors: Anchors::Official(OfficialAnchors {
			attestation_root_sha256: &"ab".repeat(32),
			approved_digests: &[],
			tokens_from: 0,
			project_id: "open-grind-push",
		}),
	})
	.map(|_| ())
}

#[test]
fn the_crate_as_built_takes_official_anchors_for_one_origin_only() {
	assert_eq!(built("https://push.opengrind.org"), Ok(()));
	for url in [
		"https://push.opengrind.org:8443",
		"https://opengrind.org",
		"https://localhost",
		"https://127.0.0.1:8443",
		"https://relay.example.org",
	] {
		assert_eq!(built(url), Err(ConfigError::OfficialUrl), "{url}");
	}
}
