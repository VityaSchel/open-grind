use boring2::error::ErrorStack;
use boring2::ssl::{
	ConnectConfiguration, SslConnector, SslMethod, SslVerifyMode, SslVersion,
};
use boring2::x509::store::X509StoreBuilder;
use boring2::x509::X509;
use tokio::net::TcpStream;
use tokio_boring2::SslStream;

use super::ALPN_HTTP1;
use crate::error::Transient;

pub(crate) fn web_pki_roots() -> Vec<X509> {
	webpki_root_certs::TLS_SERVER_ROOT_CERTS
		.iter()
		.filter_map(|der| X509::from_der(der).ok())
		.collect()
}

pub(super) async fn handshake(
	host: &str,
	roots: &[X509],
	stream: TcpStream,
) -> Result<SslStream<TcpStream>, Transient> {
	let configuration = configuration(roots).map_err(|_| Transient::Tls)?;
	tokio_boring2::connect(configuration, host, stream)
		.await
		.map_err(|_| Transient::Tls)
}

fn configuration(roots: &[X509]) -> Result<ConnectConfiguration, ErrorStack> {
	let mut builder = SslConnector::builder(SslMethod::tls_client())?;
	builder.set_min_proto_version(Some(SslVersion::TLS1_2))?;
	builder.set_alpn_protos(ALPN_HTTP1)?;
	let mut store = X509StoreBuilder::new()?;
	for root in roots {
		store.add_cert(root.clone())?;
	}
	builder.set_cert_store(store.build());
	builder.set_verify(SslVerifyMode::PEER);
	Ok(builder.build().configure()?.verify_hostname(true))
}
