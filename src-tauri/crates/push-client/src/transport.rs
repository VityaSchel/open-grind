use std::time::Duration;

use boring2::error::ErrorStack;
use boring2::sha::sha256;
use boring2::ssl::{
	ConnectConfiguration, SslConnector, SslMethod, SslVerifyMode, SslVersion,
};
use boring2::x509::store::X509StoreBuilder;
use boring2::x509::X509;
use bytes::Bytes;
use http::header::{CACHE_CONTROL, CONTENT_TYPE, HOST, RETRY_AFTER};
use http::{HeaderMap, Method, Request, StatusCode};
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::client::conn::http1::{self, SendRequest};
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::config::Endpoint;
use crate::error::Transient;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const REUSE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
const ALPN_HTTP1: &[u8] = b"\x08http/1.1";
const JSON: &str = "application/json";
const NO_STORE: &str = "no-store";

#[derive(Clone)]
pub(crate) enum ServerCertificate {
	Attested,
	Roots(Vec<X509>),
}

pub(crate) fn web_pki_roots() -> Vec<X509> {
	webpki_root_certs::TLS_SERVER_ROOT_CERTS
		.iter()
		.filter_map(|der| X509::from_der(der).ok())
		.collect()
}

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

pub(crate) async fn connect(
	endpoint: &Endpoint,
	certificate: &ServerCertificate,
) -> Result<Connection, Transient> {
	let tcp = timeout(
		CONNECT_TIMEOUT,
		TcpStream::connect((endpoint.host.as_str(), endpoint.port)),
	)
	.await
	.map_err(|_| Transient::Timeout)?
	.map_err(|_| Transient::Network)?;
	let configuration =
		tls_configuration(certificate).map_err(|_| Transient::Tls)?;
	let tls = timeout(
		CONNECT_TIMEOUT,
		tokio_boring2::connect(configuration, &endpoint.host, tcp),
	)
	.await
	.map_err(|_| Transient::Timeout)?
	.map_err(|_| Transient::Tls)?;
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

fn tls_configuration(
	certificate: &ServerCertificate,
) -> Result<ConnectConfiguration, ErrorStack> {
	let mut builder = SslConnector::builder(SslMethod::tls_client())?;
	builder.set_min_proto_version(Some(SslVersion::TLS1_2))?;
	builder.set_alpn_protos(ALPN_HTTP1)?;
	match certificate {
		ServerCertificate::Attested => builder.set_verify(SslVerifyMode::NONE),
		ServerCertificate::Roots(roots) => {
			let mut store = X509StoreBuilder::new()?;
			for root in roots {
				store.add_cert(root.clone())?;
			}
			builder.set_cert_store(store.build());
			builder.set_verify(SslVerifyMode::PEER);
		}
	}
	let verify_hostname = matches!(certificate, ServerCertificate::Roots(_));
	Ok(builder
		.build()
		.configure()?
		.verify_hostname(verify_hostname))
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
