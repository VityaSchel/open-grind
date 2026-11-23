use std::sync::Arc;
use std::time::Duration;

use boring2::ssl::SslVersion;
use boring2::x509::extension::{BasicConstraints, ExtendedKeyUsage, KeyUsage};
use boring2::x509::X509;
use http::StatusCode;
use tokio::net::TcpListener;
use tokio::time::timeout;

use super::{
	connect_attested, connect_web_pki, spki_sha256, validity, web_pki_roots,
	Connection, Limits,
};
use crate::attestation::tls_nonce;
use crate::config::Endpoint;
use crate::error::Transient;
use crate::test_support::{
	digital_signature, ec_key, go_certificate, hex, local_ca, names, now,
	server_auth, web_root, Answer, Identity, MockServer, ProfileExtension,
	ServerLeaf, DAY, GO_BOOT,
};

const SHORT: Duration = Duration::from_millis(200);
const WELL_UNDER_THE_DEFAULTS: Duration = Duration::from_secs(10);

fn endpoint(server: &MockServer) -> Endpoint {
	Endpoint::parse(&server.url()).unwrap()
}

async fn attested(
	endpoint: &Endpoint,
	now: i64,
) -> Result<Connection, Transient> {
	connect_attested(endpoint, now, Limits::DEFAULT).await
}

async fn over_web_pki(
	endpoint: &Endpoint,
	roots: &[X509],
) -> Result<Connection, Transient> {
	connect_web_pki(endpoint, roots, Limits::DEFAULT).await
}

fn trusted() -> Vec<X509> {
	vec![web_root().0.clone()]
}

async fn echo_server(identity: Identity) -> MockServer {
	MockServer::start(
		vec![identity],
		Arc::new(|seen, _| match seen.path.as_str() {
			"/never" => Answer::never(),
			"/retry" => Answer::new(503, "").with("retry-after", "10"),
			"/retry-hour" => Answer::new(503, "").with("retry-after", "3600"),
			"/retry-past" => Answer::new(503, "").with("retry-after", "3601"),
			"/retry-huge" => {
				Answer::new(503, "").with("retry-after", "9223372036854775")
			}
			"/retry-overflow" => {
				Answer::new(503, "").with("retry-after", "99999999999999999999")
			}
			"/retry-date" => Answer::new(429, "")
				.with("retry-after", "Wed, 21 Oct 2026 07:28:00 GMT"),
			"/huge" => Answer::new(200, vec![b'x'; 64 * 1024 + 1]),
			_ => Answer::new(200, seen.body.clone()),
		}),
	)
	.await
}

async fn connected(server: &MockServer) -> Connection {
	over_web_pki(&endpoint(server), &trusted()).await.unwrap()
}

async fn refused_when_attested(identity: Identity) {
	let server = echo_server(identity).await;
	assert_eq!(
		attested(&endpoint(&server), now()).await.err(),
		Some(Transient::Tls)
	);
	assert!(server.seen().is_empty());
}

#[tokio::test]
async fn a_profile_server_is_reached_and_its_own_spki_reported() {
	let identity = Identity::official();
	let spki = identity.spki_sha256();
	let server = echo_server(identity).await;
	let mut connection = attested(&endpoint(&server), now()).await.unwrap();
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
	assert!(attested(&endpoint(&held), now()).await.is_ok());
	refused_when_attested(Identity::official().signing_with(ec_key())).await;
}

#[tokio::test]
async fn the_attested_path_needs_tls_1_3() {
	let server =
		echo_server(Identity::official().speaking_only(SslVersion::TLS1_3))
			.await;
	assert!(attested(&endpoint(&server), now()).await.is_ok());
	for outdated in [SslVersion::TLS1, SslVersion::TLS1_1, SslVersion::TLS1_2] {
		refused_when_attested(Identity::official().speaking_at_most(outdated))
			.await;
	}
}

#[tokio::test]
async fn the_web_pki_path_still_needs_only_tls_1_2() {
	for version in [SslVersion::TLS1_2, SslVersion::TLS1_3] {
		let server =
			echo_server(Identity::web_pki().speaking_only(version)).await;
		assert!(over_web_pki(&endpoint(&server), &trusted()).await.is_ok());
	}
	let outdated =
		echo_server(Identity::web_pki().speaking_at_most(SslVersion::TLS1_1))
			.await;
	assert_eq!(
		over_web_pki(&endpoint(&outdated), &trusted()).await.err(),
		Some(Transient::Tls)
	);
}

#[test]
fn the_spki_hash_is_the_one_go_computes_for_its_certificate() {
	let hash = spki_sha256(&go_certificate()).unwrap();
	assert_eq!(
		hex(&hash),
		"72b9d576266a6a8da07a08e971b58c105c849d277ac54081a4ee4764771a6c63"
	);
	assert_eq!(
		tls_nonce(&hash),
		"push-tls-v1:crnVdiZqao2gegjpcbWMEFyEnSd6xUCBpO5HZHcabGM"
	);
}

#[test]
fn the_validity_of_a_certificate_is_read_as_unix_seconds() {
	let starts = GO_BOOT - 3600;
	assert_eq!(
		validity(&go_certificate()),
		Some(starts..=starts + 14 * DAY)
	);
}

#[tokio::test]
async fn a_connection_is_reused_only_inside_its_certificates_window() {
	let starts = now() - 100;
	let ends = now() + 100;
	let leaf = ServerLeaf {
		valid: (starts, ends),
		..ServerLeaf::default()
	};
	let server = echo_server(Identity::leaf(leaf)).await;
	let mut connection = attested(&endpoint(&server), now()).await.unwrap();
	for inside in [starts, now(), ends] {
		assert!(connection.reusable(inside).await);
	}
	for outside in [starts - 1, ends + 1, i64::MIN, i64::MAX] {
		assert!(!connection.reusable(outside).await);
	}
}

async fn silent_server() -> (TcpListener, Endpoint) {
	let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
	let port = listener.local_addr().unwrap().port();
	let endpoint =
		Endpoint::parse(&format!("https://localhost:{port}")).unwrap();
	(listener, endpoint)
}

#[tokio::test]
async fn a_handshake_that_never_answers_times_out() {
	let (_listener, endpoint) = silent_server().await;
	let limits = Limits {
		connect: SHORT,
		..Limits::DEFAULT
	};
	let roots = trusted();
	let (attested, over_web_pki) = timeout(WELL_UNDER_THE_DEFAULTS, async {
		tokio::join!(
			connect_attested(&endpoint, now(), limits),
			connect_web_pki(&endpoint, &roots, limits),
		)
	})
	.await
	.unwrap();
	assert_eq!(attested.err(), Some(Transient::Timeout));
	assert_eq!(over_web_pki.err(), Some(Transient::Timeout));
}

#[tokio::test]
async fn a_request_that_never_answers_times_out() {
	let server = echo_server(Identity::official()).await;
	let limits = Limits {
		request: SHORT,
		reuse: SHORT,
		..Limits::DEFAULT
	};
	let mut connection = connect_attested(&endpoint(&server), now(), limits)
		.await
		.unwrap();
	let outcome = timeout(WELL_UNDER_THE_DEFAULTS, connection.get("/never"))
		.await
		.unwrap();
	assert_eq!(outcome.err(), Some(Transient::Timeout));
	assert!(!connection.reusable(now()).await);
}

#[test]
fn the_default_limits_are_the_documented_ones() {
	assert_eq!(Limits::DEFAULT.connect, Duration::from_secs(15));
	assert_eq!(Limits::DEFAULT.request, Duration::from_secs(30));
	assert_eq!(Limits::DEFAULT.reuse, Duration::from_secs(5));
}

#[tokio::test]
async fn the_attested_path_checks_the_name_of_the_host_it_connects_to() {
	let server = echo_server(Identity::official()).await;
	let by_address =
		Endpoint::parse(&format!("https://127.0.0.1:{}", server.port)).unwrap();
	assert_eq!(
		attested(&by_address, now()).await.err(),
		Some(Transient::Tls)
	);
	assert!(server.seen().is_empty());
}

#[tokio::test]
async fn the_attested_path_judges_the_window_by_the_given_clock() {
	let server = echo_server(Identity::official()).await;
	for skewed in [now() - 2 * 3600, now() + 15 * DAY] {
		assert_eq!(
			attested(&endpoint(&server), skewed).await.err(),
			Some(Transient::Tls)
		);
	}
}

#[tokio::test]
async fn the_web_pki_path_refuses_the_official_profile() {
	let server = echo_server(Identity::official()).await;
	assert_eq!(
		over_web_pki(&endpoint(&server), &trusted()).await.err(),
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
async fn retry_after_is_clamped_to_an_hour() {
	let server = echo_server(Identity::web_pki()).await;
	let mut connection = connected(&server).await;
	for (path, expected) in [
		("/retry-hour", Some(3600)),
		("/retry-past", Some(3600)),
		("/retry-huge", Some(3600)),
		("/retry-overflow", None),
	] {
		assert_eq!(
			connection.get(path).await.unwrap().retry_after,
			expected.map(Duration::from_secs),
			"{path}"
		);
	}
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
		over_web_pki(&by_address, &trusted()).await.err(),
		Some(Transient::Tls)
	);
}

#[tokio::test]
async fn an_ip_san_certificate_is_checked_against_the_address() {
	let server = echo_server(Identity::emulator_host()).await;
	let local = vec![local_ca().0.clone()];
	let by_address =
		Endpoint::parse(&format!("https://127.0.0.1:{}", server.port)).unwrap();
	let mut connection = over_web_pki(&by_address, &local).await.unwrap();
	assert!(connection.get("/").await.is_ok());
	assert_eq!(
		over_web_pki(&endpoint(&server), &local).await.err(),
		Some(Transient::Tls)
	);
	assert_eq!(
		over_web_pki(&by_address, &trusted()).await.err(),
		Some(Transient::Tls)
	);
}

#[tokio::test]
async fn the_bundled_web_pki_roots_do_not_trust_the_test_root() {
	let server = echo_server(Identity::web_pki()).await;
	assert_eq!(
		over_web_pki(&endpoint(&server), &web_pki_roots())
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
		over_web_pki(&closed, &trusted()).await.err(),
		Some(Transient::Network)
	);
	assert_eq!(
		attested(&closed, now()).await.err(),
		Some(Transient::Network)
	);
}

#[test]
fn the_bundled_web_pki_roots_parse() {
	assert!(web_pki_roots().len() > 100);
}
