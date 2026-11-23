use std::sync::Arc;
use std::time::Duration;

use boring2::ssl::SslVersion;
use boring2::x509::extension::{BasicConstraints, ExtendedKeyUsage, KeyUsage};
use boring2::x509::X509;
use http::StatusCode;

use super::{connect_attested, connect_web_pki, web_pki_roots, Connection};
use crate::config::Endpoint;
use crate::error::Transient;
use crate::test_support::{
	digital_signature, ec_key, local_ca, names, now, server_auth, web_root,
	Answer, Identity, MockServer, ProfileExtension, ServerLeaf, DAY,
};

fn endpoint(server: &MockServer) -> Endpoint {
	Endpoint::parse(&server.url()).unwrap()
}

fn trusted() -> Vec<X509> {
	vec![web_root().0.clone()]
}

async fn echo_server(identity: Identity) -> MockServer {
	MockServer::start(
		vec![identity],
		Arc::new(|seen, _| match seen.path.as_str() {
			"/retry" => Answer::new(503, "").with("retry-after", "10"),
			"/retry-date" => Answer::new(429, "")
				.with("retry-after", "Wed, 21 Oct 2026 07:28:00 GMT"),
			"/huge" => Answer::new(200, vec![b'x'; 64 * 1024 + 1]),
			_ => Answer::new(200, seen.body.clone()),
		}),
	)
	.await
}

async fn connected(server: &MockServer) -> Connection {
	connect_web_pki(&endpoint(server), &trusted())
		.await
		.unwrap()
}

async fn refused_when_attested(identity: Identity) {
	let server = echo_server(identity).await;
	assert_eq!(
		connect_attested(&endpoint(&server), now()).await.err(),
		Some(Transient::Tls)
	);
	assert!(server.seen().is_empty());
}

#[tokio::test]
async fn a_profile_server_is_reached_and_its_own_spki_reported() {
	let identity = Identity::official();
	let spki = identity.spki_sha256();
	let server = echo_server(identity).await;
	let mut connection =
		connect_attested(&endpoint(&server), now()).await.unwrap();
	assert_eq!(connection.spki_sha256(), &spki);
	assert!(connection.get("/v1/attestation").await.is_ok());
}

#[tokio::test]
async fn a_server_outside_the_profile_is_refused_before_any_request() {
	let key_cert_sign = KeyUsage::new()
		.critical()
		.digital_signature()
		.key_cert_sign()
		.build()
		.unwrap();
	let client_auth = ExtendedKeyUsage::new().client_auth().build().unwrap();
	let authority = BasicConstraints::new().critical().ca().build().unwrap();
	let other_host = names(|names| {
		names.dns("push.opengrind.org");
	});
	for leaf in [
		ServerLeaf::replacing(authority, ProfileExtension::BasicConstraints),
		ServerLeaf::replacing(key_cert_sign, ProfileExtension::KeyUsage),
		ServerLeaf::replacing(client_auth, ProfileExtension::ExtendedKeyUsage),
		ServerLeaf::replacing(other_host, ProfileExtension::SubjectAltName),
		ServerLeaf::adding(digital_signature()),
		ServerLeaf::adding(server_auth()),
		ServerLeaf {
			signer: Some(ec_key()),
			..ServerLeaf::default()
		},
		ServerLeaf {
			valid: (now() - 15 * DAY, now() - 60),
			..ServerLeaf::default()
		},
		ServerLeaf {
			valid: (now() + 60, now() + 14 * DAY),
			..ServerLeaf::default()
		},
	] {
		refused_when_attested(Identity::leaf(leaf)).await;
	}
}

#[tokio::test]
async fn a_server_sending_a_second_certificate_is_refused() {
	let other = Identity::official().certificate().clone();
	refused_when_attested(Identity::official().followed_by(other)).await;
	refused_when_attested(
		Identity::official().followed_by(web_root().0.clone()),
	)
	.await;
}

#[tokio::test]
async fn a_ca_issued_certificate_is_refused_on_the_attested_path() {
	refused_when_attested(Identity::web_pki()).await;
	refused_when_attested(Identity::emulator_host()).await;
}

#[tokio::test]
async fn a_server_without_the_certificates_key_is_refused() {
	let held =
		echo_server(Identity::official().signing_with_its_own_key()).await;
	assert!(connect_attested(&endpoint(&held), now()).await.is_ok());
	refused_when_attested(Identity::official().signing_with(ec_key())).await;

	let older = || Identity::official().speaking_at_most(SslVersion::TLS1_2);
	let held = echo_server(older().signing_with_its_own_key()).await;
	assert!(connect_attested(&endpoint(&held), now()).await.is_ok());
	refused_when_attested(older().signing_with(ec_key())).await;
}

#[tokio::test]
async fn the_attested_path_needs_tls_1_2() {
	let server =
		echo_server(Identity::official().speaking_at_most(SslVersion::TLS1_2))
			.await;
	assert!(connect_attested(&endpoint(&server), now()).await.is_ok());
	for outdated in [SslVersion::TLS1, SslVersion::TLS1_1] {
		refused_when_attested(Identity::official().speaking_at_most(outdated))
			.await;
	}
}

#[tokio::test]
async fn the_attested_path_checks_the_name_of_the_host_it_connects_to() {
	let server = echo_server(Identity::official()).await;
	let by_address =
		Endpoint::parse(&format!("https://127.0.0.1:{}", server.port)).unwrap();
	assert_eq!(
		connect_attested(&by_address, now()).await.err(),
		Some(Transient::Tls)
	);
	assert!(server.seen().is_empty());
}

#[tokio::test]
async fn the_attested_path_judges_the_window_by_the_given_clock() {
	let server = echo_server(Identity::official()).await;
	for skewed in [now() - 2 * 3600, now() + 15 * DAY] {
		assert_eq!(
			connect_attested(&endpoint(&server), skewed).await.err(),
			Some(Transient::Tls)
		);
	}
}

#[tokio::test]
async fn the_web_pki_path_refuses_the_official_profile() {
	let server = echo_server(Identity::official()).await;
	assert_eq!(
		connect_web_pki(&endpoint(&server), &trusted()).await.err(),
		Some(Transient::Tls)
	);
	assert!(server.seen().is_empty());
}

#[tokio::test]
async fn the_connection_reports_the_spki_of_the_certificate_it_was_served() {
	let identity = Identity::web_pki();
	let spki = identity.spki_sha256();
	let server = echo_server(identity).await;
	assert_eq!(connected(&server).await.spki_sha256(), &spki);
}

#[tokio::test]
async fn a_get_sends_only_host_and_no_store() {
	let server = echo_server(Identity::web_pki()).await;
	let reply = connected(&server).await.get("/v1/keys").await.unwrap();
	assert_eq!(reply.status, StatusCode::OK);
	let seen = &server.seen()[0];
	assert_eq!(seen.method, "GET");
	assert_eq!(seen.path, "/v1/keys");
	assert_eq!(
		seen.headers,
		vec![
			("host".to_owned(), format!("localhost:{}", server.port)),
			("cache-control".to_owned(), "no-store".to_owned()),
		]
	);
}

#[tokio::test]
async fn a_post_sends_its_json_body_and_nothing_identifying() {
	let server = echo_server(Identity::web_pki()).await;
	let reply = connected(&server)
		.await
		.post("/v1/lookup", br#"{"p256dh":"x"}"#.to_vec())
		.await
		.unwrap();
	assert_eq!(&reply.body[..], br#"{"p256dh":"x"}"#);
	let seen = &server.seen()[0];
	let mut names: Vec<&str> =
		seen.headers.iter().map(|(name, _)| name.as_str()).collect();
	names.sort();
	assert_eq!(
		names,
		["cache-control", "content-length", "content-type", "host"]
	);
	assert_eq!(seen.header("content-type"), Some("application/json"));
	assert_eq!(seen.header("cache-control"), Some("no-store"));
}

#[tokio::test]
async fn retry_after_is_read_in_seconds_only() {
	let server = echo_server(Identity::web_pki()).await;
	let mut connection = connected(&server).await;
	let reply = connection.get("/retry").await.unwrap();
	assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
	assert_eq!(reply.retry_after, Some(Duration::from_secs(10)));
	let reply = connection.get("/retry-date").await.unwrap();
	assert_eq!(reply.retry_after, None);
}

#[tokio::test]
async fn an_oversized_response_is_malformed() {
	let server = echo_server(Identity::web_pki()).await;
	assert_eq!(
		connected(&server).await.get("/huge").await.err(),
		Some(Transient::MalformedResponse)
	);
}

#[tokio::test]
async fn a_certificate_for_another_host_is_refused() {
	let server = echo_server(Identity::web_pki()).await;
	let by_address =
		Endpoint::parse(&format!("https://127.0.0.1:{}", server.port)).unwrap();
	assert_eq!(
		connect_web_pki(&by_address, &trusted()).await.err(),
		Some(Transient::Tls)
	);
}

#[tokio::test]
async fn an_ip_san_certificate_is_checked_against_the_address() {
	let server = echo_server(Identity::emulator_host()).await;
	let local = vec![local_ca().0.clone()];
	let by_address =
		Endpoint::parse(&format!("https://127.0.0.1:{}", server.port)).unwrap();
	let mut connection = connect_web_pki(&by_address, &local).await.unwrap();
	assert!(connection.get("/").await.is_ok());
	assert_eq!(
		connect_web_pki(&endpoint(&server), &local).await.err(),
		Some(Transient::Tls)
	);
	assert_eq!(
		connect_web_pki(&by_address, &trusted()).await.err(),
		Some(Transient::Tls)
	);
}

#[tokio::test]
async fn the_bundled_web_pki_roots_do_not_trust_the_test_root() {
	let server = echo_server(Identity::web_pki()).await;
	assert_eq!(
		connect_web_pki(&endpoint(&server), &web_pki_roots())
			.await
			.err(),
		Some(Transient::Tls)
	);
}

#[tokio::test]
async fn a_refused_connection_is_a_network_failure() {
	let server = echo_server(Identity::web_pki()).await;
	let closed = Endpoint {
		port: 1,
		..endpoint(&server)
	};
	assert_eq!(
		connect_web_pki(&closed, &trusted()).await.err(),
		Some(Transient::Network)
	);
	assert_eq!(
		connect_attested(&closed, now()).await.err(),
		Some(Transient::Network)
	);
}

#[test]
fn the_bundled_web_pki_roots_parse() {
	assert!(web_pki_roots().len() > 100);
}
