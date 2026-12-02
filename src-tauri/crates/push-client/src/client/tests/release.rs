use std::collections::BTreeSet;

use crate::client::PushClient;
use crate::config::{Anchors, Endpoint, OfficialAnchors, ServerConfig, Trust};
use crate::test_support::{hex, root_sha256, DIGEST};

const OFFICIAL_URL: &str = "https://push.opengrind.org";
const OFFICIAL_PROJECT: &str = "opengrind-push";

#[test]
fn a_release_build_keeps_the_official_server() {
	let root = hex(&root_sha256());
	let client = PushClient::new(&ServerConfig {
		url: OFFICIAL_URL,
		anchors: Anchors::Official(OfficialAnchors {
			attestation_root_sha256: &root,
			approved_digests: &[DIGEST],
			tokens_from: 0,
			project_id: OFFICIAL_PROJECT,
		}),
	})
	.unwrap();
	assert_eq!(client.endpoint, Endpoint::parse(OFFICIAL_URL).unwrap());
	let Trust::Official(official) = &client.trust else {
		panic!("the client trusts custom keys");
	};
	assert_eq!(official.project_id, OFFICIAL_PROJECT);
	assert_eq!(
		official.approved_digests,
		BTreeSet::from([DIGEST.to_owned()])
	);
	assert_eq!(official.audience(OFFICIAL_URL), OFFICIAL_URL);
}
