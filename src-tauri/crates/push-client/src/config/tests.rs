use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

#[cfg(feature = "e2e-root")]
use super::CustomAnchors;
use super::{
	is_image_digest, Anchors, ConfigError, Endpoint, OfficialAnchors,
	ServerConfig, Trust,
};
#[cfg(feature = "e2e-root")]
use crate::test_support::local_ca;
use crate::test_support::{
	custom_anchors, hex, root_sha256, DIGEST, NEXT_DIGEST, PROJECT, RELAY_KEY,
	VAPID_KEY,
};
use crate::PushClient;

fn official(anchors: OfficialAnchors<'_>) -> Result<PushClient, ConfigError> {
	PushClient::new(&ServerConfig {
		url: "https://push.opengrind.org",
		anchors: Anchors::Official(anchors),
	})
}

fn valid(root: &str) -> OfficialAnchors<'_> {
	OfficialAnchors {
		attestation_root_sha256: root,
		approved_digests: &[DIGEST, NEXT_DIGEST],
		tokens_from: 0,
		project_id: PROJECT,
	}
}

fn custom(relay_key: &str, vapid_key: &str) -> Result<PushClient, ConfigError> {
	PushClient::new(&ServerConfig {
		url: "https://relay.example.org",
		anchors: Anchors::Custom(custom_anchors(relay_key, vapid_key)),
	})
}

#[test]
fn an_origin_url_parses_into_host_port_and_audience() {
	assert_eq!(
		Endpoint::parse("https://push.opengrind.org"),
		Some(Endpoint {
			origin: "https://push.opengrind.org".to_owned(),
			authority: "push.opengrind.org".to_owned(),
			host: "push.opengrind.org".to_owned(),
			port: 443,
			dialed: None,
			#[cfg(debug_assertions)]
			connect: None,
		})
	);
	assert_eq!(
		Endpoint::parse("https://relay.example.org:8443/"),
		Some(Endpoint {
			origin: "https://relay.example.org:8443".to_owned(),
			authority: "relay.example.org:8443".to_owned(),
			host: "relay.example.org".to_owned(),
			port: 8443,
			dialed: None,
			#[cfg(debug_assertions)]
			connect: None,
		})
	);
	assert_eq!(
		Endpoint::parse("https://[::1]:8443").map(|endpoint| endpoint.host),
		Some("::1".to_owned())
	);
}

#[test]
fn only_a_bare_https_origin_is_a_server_url() {
	for url in [
		"http://push.opengrind.org",
		"push.opengrind.org",
		"https://push.opengrind.org/v1",
		"https://push.opengrind.org/?x=1",
		"https://user@push.opengrind.org",
		"",
	] {
		assert_eq!(Endpoint::parse(url), None, "{url}");
	}
}

#[test]
fn official_anchors_parse() {
	let root = hex(&root_sha256());
	assert!(official(valid(&root)).is_ok());
	assert!(official(OfficialAnchors {
		approved_digests: &[],
		..valid(&root)
	})
	.is_ok());
}

#[test]
fn a_digest_is_a_lowercase_sha256_reference() {
	assert!(is_image_digest(DIGEST));
	for digest in [
		"",
		"sha256:",
		&DIGEST.to_uppercase(),
		&DIGEST.replace("sha256:", "sha512:"),
		&DIGEST[..DIGEST.len() - 1],
		&format!("{DIGEST}1"),
		&DIGEST.replacen('1', "g", 1),
	] {
		assert!(!is_image_digest(digest), "{digest}");
	}
}

#[test]
fn a_malformed_approved_digest_is_a_config_error() {
	let root = hex(&root_sha256());
	let uppercase = DIGEST.to_uppercase();
	for malformed in ["sha256:abc", "latest", uppercase.as_str()] {
		assert_eq!(
			official(OfficialAnchors {
				approved_digests: &[DIGEST, malformed],
				..valid(&root)
			})
			.err(),
			Some(ConfigError::ApprovedDigest),
			"{malformed}"
		);
	}
}

#[test]
fn each_malformed_official_anchor_is_named() {
	let root = hex(&root_sha256());
	let valid = valid(&root);
	let short_root = "ab".repeat(31);
	let signed_root = format!("+{}", "a".repeat(63));
	for malformed_root in [short_root.as_str(), signed_root.as_str()] {
		assert_eq!(
			official(OfficialAnchors {
				attestation_root_sha256: malformed_root,
				..valid
			})
			.err(),
			Some(ConfigError::AttestationRoot)
		);
	}
	assert_eq!(
		official(OfficialAnchors {
			project_id: "",
			..valid
		})
		.err(),
		Some(ConfigError::ProjectId)
	);
}

#[test]
fn a_negative_token_floor_is_a_config_error() {
	let root = hex(&root_sha256());
	let from = |tokens_from: i64| {
		official(OfficialAnchors {
			tokens_from,
			..valid(&root)
		})
		.map(|_| ())
	};
	for negative in [-1, i64::MIN] {
		assert_eq!(from(negative), Err(ConfigError::TokensFrom));
	}
	for floor in [0, 1, i64::MAX] {
		assert_eq!(from(floor), Ok(()));
	}
}

#[test]
fn official_anchors_are_bound_to_the_official_origin() {
	let root = hex(&root_sha256());
	let built = |url: &str| {
		PushClient::new(&ServerConfig {
			url,
			anchors: Anchors::Official(valid(&root)),
		})
		.map(|_| ())
	};
	for url in ["https://push.opengrind.org", "https://push.opengrind.org/"] {
		assert_eq!(built(url), Ok(()), "{url}");
	}
	for url in [
		"https://push.opengrind.org:443",
		"https://push.opengrind.org:8443",
		"https://push.opengrind.org.",
		"https://PUSH.opengrind.org",
		"https://www.push.opengrind.org",
		"https://push.opengrind.org.example.org",
		"https://opengrind.org",
		"https://push.example.org",
		"https://localhost",
		"https://localhost:8443",
		"https://127.0.0.1",
	] {
		assert_eq!(built(url), Err(ConfigError::OfficialUrl), "{url}");
	}
	assert_eq!(built("http://push.opengrind.org"), Err(ConfigError::Url));
}

#[test]
fn custom_anchors_are_not_bound_to_an_origin() {
	for url in ["https://push.opengrind.org", "https://relay.example.org"] {
		assert!(PushClient::new(&ServerConfig {
			url,
			anchors: Anchors::Custom(custom_anchors(RELAY_KEY, VAPID_KEY)),
		})
		.is_ok());
	}
}

#[test]
fn only_tests_can_leave_the_official_origin() {
	let source = include_str!("../client.rs");
	let (shipped, test_only) = source
		.split_once("#[cfg(test)]\nimpl PushClient {\n\tpub(crate) fn unbound(")
		.unwrap();
	assert!(shipped.contains("\n\tfn on_any_origin("));
	assert_eq!(shipped.matches("on_any_origin(").count(), 2);
	assert_eq!(test_only.matches("on_any_origin(").count(), 1);
	assert!(!shipped.contains("unbound"));
}

#[test]
fn only_tests_can_dial_another_address() {
	for (source, uses) in [
		(include_str!("../config.rs"), 2),
		(include_str!("../transport.rs"), 1),
	] {
		let lines: Vec<&str> = source.lines().map(str::trim).collect();
		let guarded = lines
			.windows(2)
			.filter(|pair| pair[1].contains("dialed"))
			.filter(|pair| pair[0] == "#[cfg(test)]")
			.count();
		assert_eq!(guarded, uses);
		assert_eq!(source.matches("dialed").count(), uses);
	}
	let (shipped, _) = include_str!("../client.rs")
		.split_once("#[cfg(test)]\nimpl PushClient {")
		.unwrap();
	assert!(!shipped.contains("dial"));
}

const DEBUG_GATE: &str = "#[cfg(debug_assertions)]";
const DEV_TARGET_LINES: [(&str, &str); 8] = [
	("client.rs", "mod dev;"),
	("client.rs", "_ => Ok(client.toward(dev::BUILT_TARGET)),"),
	("config.rs", "pub connect: Option<String>,"),
	("config.rs", "pub audience: Option<String>,"),
	("config.rs", "connect: None,"),
	("config.rs", "if let Some(audience) = &self.audience {"),
	("config.rs", "audience: None,"),
	("transport.rs", "if let Some(connect) = &endpoint.connect {"),
];
const UNRELATED_FIELDS: [(&str, &str); 8] = [
	(
		"attestation/gate.rs",
		"fn audience_matches(audience: Option<&Value>, expected: &str) -> bool {",
	),
	("attestation/gate.rs", "pub audience: &'a str,"),
	(
		"attestation/gate.rs",
		"audience_matches(jwt.claims.get(\"aud\"), self.audience),",
	),
	(
		"client.rs",
		"audience: official.audience(&self.endpoint.origin),",
	),
	("transport.rs", "connect: Duration::from_secs(15),"),
	("transport.rs", "pub connect: Duration,"),
	("transport.rs", "timeout(limits.connect, dial(endpoint))"),
	("transport.rs", "timeout(limits.connect, handshake)"),
];

fn shipped_sources(root: &Path) -> BTreeMap<String, String> {
	let mut folders = vec![root.to_owned()];
	let mut sources = BTreeMap::new();
	while let Some(folder) = folders.pop() {
		for entry in fs::read_dir(folder).unwrap() {
			let path = entry.unwrap().path();
			let name = path
				.strip_prefix(root)
				.unwrap()
				.to_string_lossy()
				.replace('\\', "/");
			let tests_only = name.ends_with("tests")
				|| name.ends_with("tests.rs")
				|| ["client/dev", "client/dev.rs"].contains(&name.as_str())
				|| ["test_support.rs", "trust_scan.rs"]
					.contains(&name.as_str());
			if tests_only {
				continue;
			}
			if path.is_dir() {
				folders.push(path);
			} else if name.ends_with(".rs") {
				sources.insert(name, fs::read_to_string(path).unwrap());
			}
		}
	}
	sources
}

fn names_field(line: &str, field: &str) -> bool {
	line.match_indices(field).any(|(start, _)| {
		let before = line[..start].chars().next_back();
		let after = line[start + field.len()..].chars().next();
		let is_word = |character: char| {
			character.is_ascii_alphanumeric() || character == '_'
		};
		!before.is_some_and(is_word)
			&& !after.is_some_and(is_word)
			&& after != Some('(')
			&& (before == Some('.') || after == Some(':'))
	})
}

fn reaches_the_dev_target(line: &str) -> bool {
	line.contains("mod dev")
		|| line.contains("dev::")
		|| line.contains("toward(")
		|| names_field(line, "connect")
		|| names_field(line, "audience")
}

#[test]
fn only_debug_builds_can_reach_the_dev_target() {
	let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
	let sources = shipped_sources(&root);
	let mut gated = Vec::new();
	let mut ungated = Vec::new();
	let mut unrelated = BTreeSet::new();
	for (path, source) in &sources {
		let lines: Vec<&str> = source.lines().map(str::trim).collect();
		for (at, line) in lines.iter().copied().enumerate() {
			let found = (path.as_str(), line);
			if !reaches_the_dev_target(line) {
				continue;
			}
			if UNRELATED_FIELDS.contains(&found) {
				unrelated.insert(found);
			} else if at > 0 && lines[at - 1] == DEBUG_GATE {
				gated.push(found);
			} else {
				ungated.push(found);
			}
		}
	}
	assert_eq!(ungated, []);
	assert_eq!(gated, DEV_TARGET_LINES);
	assert_eq!(unrelated, BTreeSet::from(UNRELATED_FIELDS));
}

#[test]
fn custom_anchors_parse_into_the_expected_key_set() {
	let Ok(Trust::Custom(custom)) =
		Trust::parse(&Anchors::Custom(custom_anchors(RELAY_KEY, VAPID_KEY)))
	else {
		panic!("custom anchors did not parse");
	};
	assert_eq!(custom.keys.relay_key.hex(), RELAY_KEY);
	assert_eq!(custom.keys.vapid_key.base64url(), VAPID_KEY);
}

#[test]
fn malformed_custom_keys_are_named() {
	assert_eq!(custom("04ff", VAPID_KEY).err(), Some(ConfigError::RelayKey));
	assert_eq!(custom(RELAY_KEY, "BAAA").err(), Some(ConfigError::VapidKey));
}

#[test]
fn a_malformed_url_is_named() {
	let error = PushClient::new(&ServerConfig {
		url: "http://relay.example.org",
		anchors: Anchors::Custom(custom_anchors(RELAY_KEY, VAPID_KEY)),
	})
	.err();
	assert_eq!(error, Some(ConfigError::Url));
}

#[cfg(feature = "e2e-root")]
#[test]
fn an_extra_root_must_be_a_der_or_pem_certificate() {
	let built_with = |extra_root: &[u8]| {
		PushClient::new(&ServerConfig {
			url: "https://10.0.2.2:8443",
			anchors: Anchors::Custom(CustomAnchors {
				extra_root: Some(extra_root),
				..custom_anchors(RELAY_KEY, VAPID_KEY)
			}),
		})
		.map(|_| ())
	};
	let (root, _) = local_ca();
	assert_eq!(built_with(&root.to_der().unwrap()), Ok(()));
	assert_eq!(built_with(&root.to_pem().unwrap()), Ok(()));
	assert_eq!(
		built_with(b"-----BEGIN CERTIFICATE-----\nnot a certificate\n"),
		Err(ConfigError::ExtraRoot)
	);
}
