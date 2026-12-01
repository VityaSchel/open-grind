use std::cmp::Ordering;

use boring2::asn1::Asn1Time;
use boring2::error::ErrorStack;
use boring2::ssl::{
	ConnectConfiguration, SslAlert, SslConnector, SslMethod, SslVerifyError,
	SslVerifyMode, SslVersion,
};
use boring2::x509::X509Ref;
use der::asn1::{AnyRef, ObjectIdentifier, OctetStringRef};
use der::{Decode, Reader, SliceReader, Tag, TagNumber, Tagged};
use tokio::net::TcpStream;
use tokio_boring2::SslStream;

use super::ALPN_HTTP1;
use crate::error::Transient;

const BASIC_CONSTRAINTS: ObjectIdentifier =
	ObjectIdentifier::new_unwrap("2.5.29.19");
const KEY_USAGE: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.29.15");
const EXTENDED_KEY_USAGE: ObjectIdentifier =
	ObjectIdentifier::new_unwrap("2.5.29.37");
const SUBJECT_ALT_NAME: ObjectIdentifier =
	ObjectIdentifier::new_unwrap("2.5.29.17");
const CA_FALSE: &[u8] = &[0x30, 0x00];
const DIGITAL_SIGNATURE_ONLY: &[u8] = &[0x03, 0x02, 0x07, 0x80];
const SERVER_AUTH_ONLY: &[u8] = &[
	0x30, 0x0a, 0x06, 0x08, 0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01,
];
const EXTENSIONS_FIELD: Tag = Tag::ContextSpecific {
	constructed: true,
	number: TagNumber::N3,
};
const DNS_NAME: Tag = Tag::ContextSpecific {
	constructed: false,
	number: TagNumber::N2,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Refusal {
	ChainLength,
	Unreadable,
	NotYetValid,
	Expired,
	SelfSignature,
	BasicConstraints,
	KeyUsage,
	ExtendedKeyUsage,
	SubjectAltName,
	UnknownExtension,
}

type Extension = (ObjectIdentifier, Vec<u8>);

pub(super) async fn handshake(
	host: &str,
	now: i64,
	stream: TcpStream,
) -> Result<SslStream<TcpStream>, Transient> {
	let configuration = configuration(host, now).map_err(|_| Transient::Tls)?;
	let stream = tokio_boring2::connect(configuration, host, stream)
		.await
		.map_err(|_| Transient::Tls)?;
	if stream.ssl().version2() == Some(SslVersion::TLS1_3) {
		Ok(stream)
	} else {
		Err(Transient::Tls)
	}
}

fn configuration(
	host: &str,
	now: i64,
) -> Result<ConnectConfiguration, ErrorStack> {
	let mut builder = SslConnector::builder(SslMethod::tls_client())?;
	builder.set_min_proto_version(Some(SslVersion::TLS1_2))?;
	builder.set_alpn_protos(ALPN_HTTP1)?;
	let host = host.to_owned();
	builder.set_custom_verify_callback(SslVerifyMode::PEER, move |ssl| {
		let chain: Vec<&X509Ref> = ssl
			.peer_cert_chain()
			.map(|chain| chain.iter().collect())
			.unwrap_or_default();
		check(&chain, &host, now)
			.map_err(|_| SslVerifyError::Invalid(SslAlert::BAD_CERTIFICATE))
	});
	builder.build().configure()
}

fn check(chain: &[&X509Ref], host: &str, now: i64) -> Result<(), Refusal> {
	let [certificate] = chain else {
		return Err(Refusal::ChainLength);
	};
	check_window(certificate, now)?;
	check_self_signature(certificate)?;
	check_profile(certificate, host)
}

fn check_window(certificate: &X509Ref, now: i64) -> Result<(), Refusal> {
	let now = Asn1Time::from_unix(now as _).map_err(|_| Refusal::Unreadable)?;
	let starts = certificate
		.not_before()
		.compare(&now)
		.map_err(|_| Refusal::Unreadable)?;
	let ends = certificate
		.not_after()
		.compare(&now)
		.map_err(|_| Refusal::Unreadable)?;
	if starts == Ordering::Greater {
		Err(Refusal::NotYetValid)
	} else if ends == Ordering::Less {
		Err(Refusal::Expired)
	} else {
		Ok(())
	}
}

fn check_self_signature(certificate: &X509Ref) -> Result<(), Refusal> {
	let key = certificate.public_key().map_err(|_| Refusal::Unreadable)?;
	match certificate.verify(&key) {
		Ok(true) => Ok(()),
		_ => Err(Refusal::SelfSignature),
	}
}

fn check_profile(certificate: &X509Ref, host: &str) -> Result<(), Refusal> {
	let der = certificate.to_der().map_err(|_| Refusal::Unreadable)?;
	let mut extensions = extensions(&der).map_err(|_| Refusal::Unreadable)?;
	let mut take = |oid: ObjectIdentifier, refusal: Refusal| {
		extensions
			.iter()
			.position(|(found, _)| *found == oid)
			.map(|at| extensions.swap_remove(at).1)
			.ok_or(refusal)
	};
	let basic_constraints = take(BASIC_CONSTRAINTS, Refusal::BasicConstraints)?;
	let key_usage = take(KEY_USAGE, Refusal::KeyUsage)?;
	let extended_key_usage =
		take(EXTENDED_KEY_USAGE, Refusal::ExtendedKeyUsage)?;
	let subject_alt_name = take(SUBJECT_ALT_NAME, Refusal::SubjectAltName)?;
	if basic_constraints != CA_FALSE {
		return Err(Refusal::BasicConstraints);
	}
	if key_usage != DIGITAL_SIGNATURE_ONLY {
		return Err(Refusal::KeyUsage);
	}
	if extended_key_usage != SERVER_AUTH_ONLY {
		return Err(Refusal::ExtendedKeyUsage);
	}
	if !names_only(&subject_alt_name, host) {
		return Err(Refusal::SubjectAltName);
	}
	if !extensions.is_empty() {
		return Err(Refusal::UnknownExtension);
	}
	Ok(())
}

fn names_only(subject_alt_name: &[u8], host: &str) -> bool {
	SliceReader::new(subject_alt_name)
		.and_then(|mut reader| {
			let named = reader.sequence(|names| {
				let name = AnyRef::decode(names)?;
				Ok(name.tag() == DNS_NAME && name.value() == host.as_bytes())
			})?;
			reader.finish(named)
		})
		.unwrap_or(false)
}

fn extensions(certificate: &[u8]) -> der::Result<Vec<Extension>> {
	let mut reader = SliceReader::new(certificate)?;
	let extensions = reader.sequence(|certificate| {
		let extensions = certificate.sequence(|body| {
			let mut extensions = Vec::new();
			while !body.is_finished() {
				let field = AnyRef::decode(body)?;
				if field.tag() == EXTENSIONS_FIELD {
					extensions = extension_list(field.value())?;
				}
			}
			Ok(extensions)
		})?;
		AnyRef::decode(certificate)?;
		AnyRef::decode(certificate)?;
		Ok(extensions)
	})?;
	reader.finish(extensions)
}

fn extension_list(field: &[u8]) -> der::Result<Vec<Extension>> {
	let mut reader = SliceReader::new(field)?;
	let extensions = reader.sequence(|list| {
		let mut extensions = Vec::new();
		while !list.is_finished() {
			extensions.push(list.sequence(|extension| {
				let oid = ObjectIdentifier::decode(extension)?;
				Option::<bool>::decode(extension)?;
				let value = OctetStringRef::decode(extension)?;
				Ok((oid, value.as_bytes().to_vec()))
			})?);
		}
		Ok(extensions)
	})?;
	reader.finish(extensions)
}

#[cfg(test)]
mod tests;
