use std::sync::Arc;
use std::time::Duration;

use http::StatusCode;

use super::{connect, ServerCertificate};
use crate::config::Endpoint;
use crate::error::Transient;
use crate::test_support::{web_root, Answer, Identity, MockServer};

fn endpoint(server: &MockServer) -> Endpoint {
	Endpoint::parse(&server.url()).unwrap()
}

fn trusted() -> ServerCertificate {
	ServerCertificate::Roots(vec![web_root().0.clone()])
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

#[tokio::test]
async fn the_connection_reports_the_spki_of_the_certificate_it_was_served() {
	let identity = Identity::self_signed();
	let spki = identity.spki_sha256();
	let server = echo_server(identity).await;
	let connection = connect(&endpoint(&server), &ServerCertificate::Attested)
		.await
		.unwrap();
	assert_eq!(connection.spki_sha256(), &spki);
}

#[tokio::test]
async fn a_get_sends_only_host_and_no_store() {
	let server = echo_server(Identity::self_signed()).await;
	let mut connection =
		connect(&endpoint(&server), &ServerCertificate::Attested)
			.await
			.unwrap();
	let reply = connection.get("/v1/keys").await.unwrap();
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
	let server = echo_server(Identity::self_signed()).await;
	let mut connection =
		connect(&endpoint(&server), &ServerCertificate::Attested)
			.await
			.unwrap();
	let reply = connection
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
	let server = echo_server(Identity::self_signed()).await;
	let mut connection =
		connect(&endpoint(&server), &ServerCertificate::Attested)
			.await
			.unwrap();
	let reply = connection.get("/retry").await.unwrap();
	assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
	assert_eq!(reply.retry_after, Some(Duration::from_secs(10)));
	let reply = connection.get("/retry-date").await.unwrap();
	assert_eq!(reply.retry_after, None);
}

#[tokio::test]
async fn an_oversized_response_is_malformed() {
	let server = echo_server(Identity::self_signed()).await;
	let mut connection =
		connect(&endpoint(&server), &ServerCertificate::Attested)
			.await
			.unwrap();
	assert_eq!(
		connection.get("/huge").await.err(),
		Some(Transient::MalformedResponse)
	);
}

#[tokio::test]
async fn web_pki_accepts_a_certificate_for_the_host_from_a_trusted_root() {
	let server = echo_server(Identity::web_pki()).await;
	let mut connection = connect(&endpoint(&server), &trusted()).await.unwrap();
	assert!(connection.get("/").await.is_ok());
}

#[tokio::test]
async fn web_pki_refuses_an_untrusted_certificate() {
	let server = echo_server(Identity::self_signed()).await;
	assert_eq!(
		connect(&endpoint(&server), &trusted()).await.err(),
		Some(Transient::Tls)
	);
}

#[tokio::test]
async fn web_pki_refuses_a_certificate_for_another_host() {
	let server = echo_server(Identity::web_pki()).await;
	let by_address =
		Endpoint::parse(&format!("https://127.0.0.1:{}", server.port)).unwrap();
	assert_eq!(
		connect(&by_address, &trusted()).await.err(),
		Some(Transient::Tls)
	);
}

#[tokio::test]
async fn a_refused_connection_is_a_network_failure() {
	let server = echo_server(Identity::self_signed()).await;
	let closed = Endpoint {
		port: 1,
		..endpoint(&server)
	};
	assert_eq!(
		connect(&closed, &ServerCertificate::Attested).await.err(),
		Some(Transient::Network)
	);
}

#[test]
fn the_bundled_web_pki_roots_parse() {
	assert!(super::web_pki_roots().len() > 100);
}
