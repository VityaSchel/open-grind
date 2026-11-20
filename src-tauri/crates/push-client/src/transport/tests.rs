use std::sync::Arc;
use std::time::Duration;

use boring2::x509::X509;
use http::StatusCode;

use super::{connect, web_pki_roots, Connection};
use crate::config::Endpoint;
use crate::error::Transient;
use crate::test_support::{local_ca, web_root, Answer, Identity, MockServer};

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
	connect(&endpoint(server), &trusted()).await.unwrap()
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
async fn an_untrusted_certificate_is_refused_before_any_request() {
	let server = echo_server(Identity::self_signed()).await;
	assert_eq!(
		connect(&endpoint(&server), &trusted()).await.err(),
		Some(Transient::Tls)
	);
	assert!(server.seen().is_empty());
}

#[tokio::test]
async fn a_certificate_for_another_host_is_refused() {
	let server = echo_server(Identity::web_pki()).await;
	let by_address =
		Endpoint::parse(&format!("https://127.0.0.1:{}", server.port)).unwrap();
	assert_eq!(
		connect(&by_address, &trusted()).await.err(),
		Some(Transient::Tls)
	);
}

#[tokio::test]
async fn an_ip_san_certificate_is_checked_against_the_address() {
	let server = echo_server(Identity::emulator_host()).await;
	let local = vec![local_ca().0.clone()];
	let by_address =
		Endpoint::parse(&format!("https://127.0.0.1:{}", server.port)).unwrap();
	let mut connection = connect(&by_address, &local).await.unwrap();
	assert!(connection.get("/").await.is_ok());
	assert_eq!(
		connect(&endpoint(&server), &local).await.err(),
		Some(Transient::Tls)
	);
	assert_eq!(
		connect(&by_address, &trusted()).await.err(),
		Some(Transient::Tls)
	);
}

#[tokio::test]
async fn the_bundled_web_pki_roots_do_not_trust_the_test_root() {
	let server = echo_server(Identity::web_pki()).await;
	assert_eq!(
		connect(&endpoint(&server), &web_pki_roots()).await.err(),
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
		connect(&closed, &trusted()).await.err(),
		Some(Transient::Network)
	);
}

#[test]
fn the_bundled_web_pki_roots_parse() {
	assert!(web_pki_roots().len() > 100);
}
