use std::future::Future;
use std::io;
use std::ops::RangeInclusive;
use std::time::Duration;

use boring2::asn1::{Asn1Time, Asn1TimeRef};
use boring2::sha::sha256;
use boring2::x509::{X509Ref, X509};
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

const MAX_RETRY_AFTER: Duration = Duration::from_secs(60 * 60);
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
const SECONDS_PER_DAY: i64 = 24 * 60 * 60;
const ALPN_HTTP1: &[u8] = b"\x08http/1.1";
const JSON: &str = "application/json";
const NO_STORE: &str = "no-store";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
	pub connect: Duration,
	pub request: Duration,
	pub reuse: Duration,
}

impl Limits {
	pub(crate) const DEFAULT: Limits = Limits {
		connect: Duration::from_secs(15),
		request: Duration::from_secs(30),
		reuse: Duration::from_secs(5),
	};
}

pub(crate) struct Connection {
	sender: SendRequest<Full<Bytes>>,
	authority: String,
	spki_sha256: [u8; 32],
	valid: RangeInclusive<i64>,
	limits: Limits,
}

pub(crate) struct Reply {
	pub status: StatusCode,
	pub retry_after: Option<Duration>,
	pub body: Bytes,
}

pub(crate) async fn connect_attested(
	endpoint: &Endpoint,
	now: i64,
	limits: Limits,
) -> Result<Connection, Transient> {
	let tcp = connect_tcp(endpoint, limits).await?;
	let handshake = bounded::handshake(&endpoint.host, now, tcp);
	over(secured(handshake, limits).await?, endpoint, limits).await
}

pub(crate) async fn connect_web_pki(
	endpoint: &Endpoint,
	roots: &[X509],
	limits: Limits,
) -> Result<Connection, Transient> {
	let tcp = connect_tcp(endpoint, limits).await?;
	let handshake = web_pki::handshake(&endpoint.host, roots, tcp);
	over(secured(handshake, limits).await?, endpoint, limits).await
}

async fn connect_tcp(
	endpoint: &Endpoint,
	limits: Limits,
) -> Result<TcpStream, Transient> {
	timeout(limits.connect, dial(endpoint))
		.await
		.map_err(|_| Transient::Timeout)?
		.map_err(|_| Transient::Network)
}

async fn dial(endpoint: &Endpoint) -> io::Result<TcpStream> {
	#[cfg(test)]
	if let Some(address) = endpoint.dialed {
		return TcpStream::connect(address).await;
	}
	#[cfg(debug_assertions)]
	if let Some(connect) = &endpoint.connect {
		return TcpStream::connect((connect.as_str(), endpoint.port)).await;
	}
	TcpStream::connect((endpoint.host.as_str(), endpoint.port)).await
}

async fn secured(
	handshake: impl Future<Output = Result<SslStream<TcpStream>, Transient>>,
	limits: Limits,
) -> Result<SslStream<TcpStream>, Transient> {
	timeout(limits.connect, handshake)
		.await
		.map_err(|_| Transient::Timeout)?
}

async fn over(
	tls: SslStream<TcpStream>,
	endpoint: &Endpoint,
	limits: Limits,
) -> Result<Connection, Transient> {
	let certificate = tls.ssl().peer_certificate().ok_or(Transient::Tls)?;
	let spki_sha256 = spki_sha256(&certificate).ok_or(Transient::Tls)?;
	let valid = validity(&certificate).ok_or(Transient::Tls)?;
	let (sender, connection) = http1::handshake(TokioIo::new(tls))
		.await
		.map_err(|_| Transient::Network)?;
	tokio::spawn(connection);
	Ok(Connection {
		sender,
		authority: endpoint.authority.clone(),
		spki_sha256,
		valid,
		limits,
	})
}

fn spki_sha256(certificate: &X509Ref) -> Option<[u8; 32]> {
	let key = certificate.public_key().ok()?;
	Some(sha256(&key.public_key_to_der().ok()?))
}

fn validity(certificate: &X509Ref) -> Option<RangeInclusive<i64>> {
	Some(unix(certificate.not_before())?..=unix(certificate.not_after())?)
}

fn unix(time: &Asn1TimeRef) -> Option<i64> {
	let since = Asn1Time::from_unix(0).ok()?.diff(time).ok()?;
	Some(i64::from(since.days) * SECONDS_PER_DAY + i64::from(since.secs))
}

fn retry_after(headers: &HeaderMap) -> Option<Duration> {
	let seconds = headers
		.get(RETRY_AFTER)?
		.to_str()
		.ok()?
		.trim()
		.parse()
		.ok()?;
	Some(Duration::from_secs(seconds).min(MAX_RETRY_AFTER))
}

impl Connection {
	pub(crate) fn spki_sha256(&self) -> &[u8; 32] {
		&self.spki_sha256
	}

	pub(crate) async fn reusable(&mut self, now: i64) -> bool {
		self.valid.contains(&now)
			&& matches!(
				timeout(self.limits.reuse, self.sender.ready()).await,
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
		timeout(self.limits.request, self.exchange(request))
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
