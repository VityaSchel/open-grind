use std::future::Future;
use std::time::Duration;

use boring2::sha::sha256;
use boring2::x509::X509;
use bytes::Bytes;
use http::header::{CACHE_CONTROL, CONTENT_TYPE, HOST, RETRY_AFTER};
use http::{HeaderMap, Method, Request, StatusCode};
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::client::conn::http1::{self, SendRequest};
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_boring2::SslStream;

use crate::config::Endpoint;
use crate::error::Transient;

mod bounded;
mod web_pki;

pub(crate) use web_pki::web_pki_roots;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const REUSE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
const ALPN_HTTP1: &[u8] = b"\x08http/1.1";
const JSON: &str = "application/json";
const NO_STORE: &str = "no-store";

pub(crate) struct Connection {
	sender: SendRequest<Full<Bytes>>,
	authority: String,
	spki_sha256: [u8; 32],
}

pub(crate) struct Reply {
	pub status: StatusCode,
	pub retry_after: Option<Duration>,
	pub body: Bytes,
}

pub(crate) async fn connect_attested(
	endpoint: &Endpoint,
	now: i64,
) -> Result<Connection, Transient> {
	let tcp = connect_tcp(endpoint).await?;
	let tls = secured(bounded::handshake(&endpoint.host, now, tcp)).await?;
	over(tls, endpoint).await
}

pub(crate) async fn connect_web_pki(
	endpoint: &Endpoint,
	roots: &[X509],
) -> Result<Connection, Transient> {
	let tcp = connect_tcp(endpoint).await?;
	let tls = secured(web_pki::handshake(&endpoint.host, roots, tcp)).await?;
	over(tls, endpoint).await
}

async fn connect_tcp(endpoint: &Endpoint) -> Result<TcpStream, Transient> {
	timeout(
		CONNECT_TIMEOUT,
		TcpStream::connect((endpoint.host.as_str(), endpoint.port)),
	)
	.await
	.map_err(|_| Transient::Timeout)?
	.map_err(|_| Transient::Network)
}

async fn secured(
	handshake: impl Future<Output = Result<SslStream<TcpStream>, Transient>>,
) -> Result<SslStream<TcpStream>, Transient> {
	timeout(CONNECT_TIMEOUT, handshake)
		.await
		.map_err(|_| Transient::Timeout)?
}

async fn over(
	tls: SslStream<TcpStream>,
	endpoint: &Endpoint,
) -> Result<Connection, Transient> {
	let spki = tls
		.ssl()
		.peer_certificate()
		.and_then(|certificate| certificate.public_key().ok())
		.and_then(|key| key.public_key_to_der().ok())
		.ok_or(Transient::Tls)?;
	let (sender, connection) = http1::handshake(TokioIo::new(tls))
		.await
		.map_err(|_| Transient::Network)?;
	tokio::spawn(connection);
	Ok(Connection {
		sender,
		authority: endpoint.authority.clone(),
		spki_sha256: sha256(&spki),
	})
}

fn retry_after(headers: &HeaderMap) -> Option<Duration> {
	let seconds = headers
		.get(RETRY_AFTER)?
		.to_str()
		.ok()?
		.trim()
		.parse()
		.ok()?;
	Some(Duration::from_secs(seconds))
}

impl Connection {
	pub(crate) fn spki_sha256(&self) -> &[u8; 32] {
		&self.spki_sha256
	}

	pub(crate) async fn reusable(&mut self) -> bool {
		matches!(
			timeout(REUSE_TIMEOUT, self.sender.ready()).await,
			Ok(Ok(()))
		)
	}

	pub(crate) async fn get(&mut self, path: &str) -> Result<Reply, Transient> {
		self.send(Method::GET, path, None).await
	}

	pub(crate) async fn post(
		&mut self,
		path: &str,
		body: Vec<u8>,
	) -> Result<Reply, Transient> {
		self.send(Method::POST, path, Some(body)).await
	}

	async fn send(
		&mut self,
		method: Method,
		path: &str,
		body: Option<Vec<u8>>,
	) -> Result<Reply, Transient> {
		let mut request = Request::builder()
			.method(method)
			.uri(path)
			.header(HOST, &self.authority)
			.header(CACHE_CONTROL, NO_STORE);
		if body.is_some() {
			request = request.header(CONTENT_TYPE, JSON);
		}
		let request = request
			.body(Full::new(Bytes::from(body.unwrap_or_default())))
			.map_err(|_| Transient::Network)?;
		timeout(REQUEST_TIMEOUT, self.exchange(request))
			.await
			.map_err(|_| Transient::Timeout)?
	}

	async fn exchange(
		&mut self,
		request: Request<Full<Bytes>>,
	) -> Result<Reply, Transient> {
		self.sender.ready().await.map_err(|_| Transient::Network)?;
		let response = self
			.sender
			.send_request(request)
			.await
			.map_err(|_| Transient::Network)?;
		let status = response.status();
		let retry_after = retry_after(response.headers());
		let body = Limited::new(response.into_body(), MAX_RESPONSE_BYTES)
			.collect()
			.await
			.map_err(|error| {
				if error.is::<LengthLimitError>() {
					Transient::MalformedResponse
				} else {
					Transient::Network
				}
			})?
			.to_bytes();
		Ok(Reply {
			status,
			retry_after,
			body,
		})
	}
}

#[cfg(test)]
mod tests;
