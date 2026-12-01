use std::convert::Infallible;
use std::future::pending;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use boring2::asn1::Asn1Time;
use boring2::bn::{BigNum, BigNumContext};
use boring2::ec::{EcGroup, EcKey, PointConversionForm};
use boring2::hash::MessageDigest;
use boring2::nid::Nid;
use boring2::pkey::{PKey, Private};
use boring2::rsa::Rsa;
use boring2::sha::sha256;
use boring2::sign::Signer;
use boring2::ssl::{
	PrivateKeyMethod, PrivateKeyMethodError, SslAcceptor, SslMethod, SslRef,
	SslSignatureAlgorithm, SslVersion,
};
use boring2::x509::extension::{
	BasicConstraints, ExtendedKeyUsage, KeyUsage, SubjectAlternativeName,
};
use boring2::x509::{X509Builder, X509Extension, X509NameBuilder, X509};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use relay_protocol::RelayKey;
use serde_json::{json, Value};
use tokio::net::TcpListener;

use crate::config::{Anchors, CustomAnchors, OfficialAnchors, ServerConfig};
use crate::keys::{ServerKeys, VapidKey};
use crate::PushClient;

pub(crate) const AUDIENCE: &str = "https://push.opengrind.org";
pub(crate) const PROJECT: &str = "open-grind-push";
pub(crate) const DIGEST: &str =
	"sha256:1111111111111111111111111111111111111111111111111111111111111111";
pub(crate) const NEXT_DIGEST: &str =
	"sha256:2222222222222222222222222222222222222222222222222222222222222222";
pub(crate) const UNLISTED_DIGEST: &str =
	"sha256:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";
pub(crate) const RELAY_KEY: &str = concat!(
	"046b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c296",
	"4fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5",
);
pub(crate) const VAPID_KEY: &str = concat!(
	"BGsX0fLhLEJH-Lzm5WOkQPJ3A32BLeszoPShOUXYmMKW",
	"sBy9HAHlgGVxGBS1g_Bh6dQxzKmUzqExNEm_l8hArgo",
);
pub(crate) const KEYS_NONCE: &str =
	"push-keys-v1:DLJFq81XsDntJc8svOCPXNXi3AHTrx4QGMEZBOVIDOk";
pub(crate) const DAY: i64 = 86_400;
pub(crate) const GO_HOST: &str = "push.opengrind.org";
pub(crate) const GO_BOOT: i64 = 1_795_521_600;
const GO_CERTIFICATE: &str = concat!(
	"3082017c30820123a003020102020101300a06082a8648ce3d040302301d311b30190603",
	"5504031312707573682e6f70656e6772696e642e6f7267301e170d323631313234313130",
	"3030305a170d3236313230383131303030305a301d311b30190603550403131270757368",
	"2e6f70656e6772696e642e6f72673059301306072a8648ce3d020106082a8648ce3d0301",
	"07034200",
	"04fec66f519673f6c7afc3ee05afe44d9a2f4735b003e8aeb5e668283e4742f29324f200",
	"1365fc7ee833651d5401de9dbfaf7fa309044023a0a25768cb948ca01ea3543052300e06",
	"03551d0f0101ff04040302078030130603551d25040c300a06082b06010505070301300c",
	"0603551d130101ff04023000301d0603551d11041630148212707573682e6f70656e6772",
	"696e642e6f7267300a06082a8648ce3d0403020347003044022016d4ea46009e6b7539fc",
	"429ffadbba2aec47dcd757d39e50ab1ad93b019339b7022022abb1b639b2ed4fc7ee46f7",
	"501d5f92a0dac7acbf67cfa5721eb5b8289bd4be",
);

pub(crate) fn go_certificate() -> X509 {
	let der: Vec<u8> = (0..GO_CERTIFICATE.len())
		.step_by(2)
		.map(|at| u8::from_str_radix(&GO_CERTIFICATE[at..at + 2], 16).unwrap())
		.collect();
	X509::from_der(&der).unwrap()
}

pub(crate) fn now() -> i64 {
	SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.unwrap()
		.as_secs() as i64
}

pub(crate) fn ec_key() -> PKey<Private> {
	let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
	PKey::from_ec_key(EcKey::generate(&group).unwrap()).unwrap()
}

fn public_point() -> Vec<u8> {
	let key = ec_key().ec_key().unwrap();
	key.public_key()
		.to_bytes(
			key.group(),
			PointConversionForm::UNCOMPRESSED,
			&mut BigNumContext::new().unwrap(),
		)
		.unwrap()
}

pub(crate) fn fresh_keys() -> ServerKeys {
	let vapid = URL_SAFE_NO_PAD.encode(public_point());
	ServerKeys {
		relay_key: RelayKey::from_bytes(&public_point()).unwrap(),
		vapid_key: VapidKey::from_base64url(&vapid).unwrap(),
	}
}

pub(crate) fn rsa_key() -> PKey<Private> {
	PKey::from_rsa(Rsa::generate(2048).unwrap()).unwrap()
}

pub(crate) struct Issue<'a> {
	pub subject: &'a str,
	pub key: &'a PKey<Private>,
	pub issuer: Option<(&'a X509, &'a PKey<Private>)>,
	pub authority: bool,
	pub valid: (i64, i64),
	pub dns: &'a [&'a str],
	pub ips: &'a [&'a str],
}

impl<'a> Issue<'a> {
	pub(crate) fn new(subject: &'a str, key: &'a PKey<Private>) -> Issue<'a> {
		Issue {
			subject,
			key,
			issuer: None,
			authority: false,
			valid: (now() - DAY, now() + 365 * DAY),
			dns: &[],
			ips: &[],
		}
	}
}

pub(crate) fn issue(spec: Issue<'_>) -> X509 {
	static SERIAL: AtomicU32 = AtomicU32::new(1);
	let mut name = X509NameBuilder::new().unwrap();
	name.append_entry_by_nid(Nid::COMMONNAME, spec.subject)
		.unwrap();
	let name = name.build();
	let mut builder = X509Builder::new().unwrap();
	builder.set_version(2).unwrap();
	let serial = BigNum::from_u32(SERIAL.fetch_add(1, Ordering::Relaxed))
		.unwrap()
		.to_asn1_integer()
		.unwrap();
	builder.set_serial_number(&serial).unwrap();
	builder.set_subject_name(&name).unwrap();
	let (issuer, signer) = spec
		.issuer
		.map_or((None, spec.key), |(issuer, key)| (Some(issuer), key));
	builder
		.set_issuer_name(issuer.map_or(&name, |issuer| issuer.subject_name()))
		.unwrap();
	builder.set_pubkey(spec.key).unwrap();
	builder
		.set_not_before(&Asn1Time::from_unix(spec.valid.0 as _).unwrap())
		.unwrap();
	builder
		.set_not_after(&Asn1Time::from_unix(spec.valid.1 as _).unwrap())
		.unwrap();
	if spec.authority {
		builder
			.append_extension(
				BasicConstraints::new().critical().ca().build().unwrap(),
			)
			.unwrap();
		builder
			.append_extension(
				KeyUsage::new()
					.critical()
					.key_cert_sign()
					.crl_sign()
					.build()
					.unwrap(),
			)
			.unwrap();
	} else {
		builder
			.append_extension(BasicConstraints::new().build().unwrap())
			.unwrap();
	}
	if !spec.dns.is_empty() || !spec.ips.is_empty() {
		let mut san = SubjectAlternativeName::new();
		for dns in spec.dns {
			san.dns(dns);
		}
		for ip in spec.ips {
			san.ip(ip);
		}
		let san = san
			.build(
				&builder.x509v3_context(issuer.map(|issuer| &**issuer), None),
			)
			.unwrap();
		builder.append_extension(san).unwrap();
	}
	builder.sign(signer, MessageDigest::sha256()).unwrap();
	builder.build()
}

pub(crate) struct Pki {
	pub root_key: PKey<Private>,
	pub root: X509,
	pub intermediate_key: PKey<Private>,
	pub intermediate: X509,
	pub leaf_key: PKey<Private>,
	pub leaf: X509,
}

pub(crate) fn pki() -> &'static Pki {
	static PKI: OnceLock<Pki> = OnceLock::new();
	PKI.get_or_init(|| {
		let root_key = ec_key();
		let root = issue(Issue {
			authority: true,
			..Issue::new("Test Attestation Root", &root_key)
		});
		let intermediate_key = ec_key();
		let intermediate = issue(Issue {
			issuer: Some((&root, &root_key)),
			authority: true,
			..Issue::new("Test Attestation Intermediate", &intermediate_key)
		});
		let leaf_key = rsa_key();
		let leaf = issue(Issue {
			issuer: Some((&intermediate, &intermediate_key)),
			..Issue::new("Test Attestation Signer", &leaf_key)
		});
		Pki {
			root_key,
			root,
			intermediate_key,
			intermediate,
			leaf_key,
			leaf,
		}
	})
}

pub(crate) fn root_sha256() -> [u8; 32] {
	sha256(&pki().root.to_der().unwrap())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
	bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn header(chain: &[&X509]) -> Value {
	let x5c: Vec<String> = chain
		.iter()
		.map(|certificate| STANDARD.encode(certificate.to_der().unwrap()))
		.collect();
	json!({"alg": "RS256", "kid": "test", "typ": "JWT", "x5c": x5c})
}

pub(crate) fn mint(
	header: &Value,
	claims: &Value,
	key: &PKey<Private>,
) -> String {
	let signed = format!(
		"{}.{}",
		URL_SAFE_NO_PAD.encode(header.to_string()),
		URL_SAFE_NO_PAD.encode(claims.to_string())
	);
	let signature = Signer::new(MessageDigest::sha256(), key)
		.unwrap()
		.sign_oneshot_to_vec(signed.as_bytes())
		.unwrap();
	format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature))
}

pub(crate) fn token(claims: &Value) -> String {
	let pki = pki();
	mint(
		&header(&[&pki.leaf, &pki.intermediate, &pki.root]),
		claims,
		&pki.leaf_key,
	)
}

pub(crate) struct Claims<'a> {
	pub audience: &'a str,
	pub tls_nonce: String,
	pub keys_nonce: &'a str,
	pub digest: &'a str,
	pub issued: i64,
}

impl Default for Claims<'_> {
	fn default() -> Self {
		Claims {
			audience: AUDIENCE,
			tls_nonce: crate::attestation::tls_nonce(&[0; 32]),
			keys_nonce: KEYS_NONCE,
			digest: DIGEST,
			issued: now(),
		}
	}
}

pub(crate) fn claims(claims: Claims<'_>) -> Value {
	json!({
		"aud": claims.audience,
		"iss": "https://confidentialcomputing.googleapis.com",
		"sub": "https://www.googleapis.com/compute/v1/projects/open-grind-push/zones/europe-west4-a/instances/push",
		"iat": claims.issued,
		"nbf": claims.issued,
		"exp": claims.issued + 3600,
		"eat_profile": "https://cloud.google.com/confidential-computing/confidential-space/docs/reference/token-claims",
		"eat_nonce": [claims.tls_nonce, claims.keys_nonce],
		"secboot": true,
		"oemid": 11129,
		"hwmodel": "GCP_AMD_SEV",
		"swname": "CONFIDENTIAL_SPACE",
		"swversion": ["251100"],
		"dbgstat": "disabled-since-boot",
		"google_service_accounts": [],
		"submods": {
			"confidential_space": {
				"support_attributes": ["LATEST", "STABLE", "USABLE"],
				"monitoring_enabled": {"memory": false}
			},
			"container": {
				"image_reference": "europe-west4-docker.pkg.dev/open-grind-push/push/push@sha256:1111",
				"image_digest": claims.digest,
				"restart_policy": "Always",
				"image_id": "sha256:3333",
				"args": ["/push"],
				"env": {}
			},
			"gce": {
				"zone": "europe-west4-a",
				"project_id": PROJECT,
				"project_number": "123456789012",
				"instance_name": "push",
				"instance_id": "1234567890123456789"
			}
		}
	})
}

pub(crate) fn debug_image_claims(filling: Claims<'_>) -> Value {
	json!({
		"aud": filling.audience,
		"exp": filling.issued + 3600,
		"iat": filling.issued,
		"iss": "https://confidentialcomputing.googleapis.com",
		"nbf": filling.issued,
		"sub": "https://www.googleapis.com/compute/v1/projects/synthetic/zones/synthetic/instances/synthetic",
		"eat_nonce": [filling.tls_nonce, filling.keys_nonce],
		"eat_profile": "https://cloud.google.com/confidential-computing/confidential-space/docs/reference/token-claims",
		"secboot": true,
		"oemid": 11129,
		"hwmodel": "GCP_AMD_SEV",
		"swname": "CONFIDENTIAL_SPACE",
		"swversion": ["990100"],
		"dbgstat": "enabled",
		"submods": {
			"confidential_space": {
				"monitoring_enabled": {"memory": false}
			},
			"container": {
				"image_reference": "registry.example/synthetic@sha256:synthetic",
				"image_digest": filling.digest,
				"restart_policy": "Always",
				"image_id": "sha256:synthetic",
				"env": {
					"HOSTNAME": "synthetic",
					"PATH": "/synthetic/bin",
					"SSL_CERT_FILE": "/synthetic/certificates"
				},
				"args": ["/synthetic"]
			},
			"gce": {
				"zone": "synthetic-zone",
				"project_id": PROJECT,
				"project_number": "100000000001",
				"instance_name": "synthetic",
				"instance_id": "1000000000000000001"
			}
		},
		"google_service_accounts": ["synthetic@service-account.example"]
	})
}

pub(crate) fn production_claims(filling: Claims<'_>) -> Value {
	let mut claims = debug_image_claims(filling);
	claims["dbgstat"] = json!("disabled-since-boot");
	claims["submods"]["confidential_space"]["support_attributes"] =
		json!(["LATEST", "STABLE", "USABLE"]);
	claims
}

#[derive(Debug, Clone)]
pub(crate) struct Seen {
	pub connection: usize,
	pub method: String,
	pub path: String,
	pub headers: Vec<(String, String)>,
	pub body: Vec<u8>,
}

impl Seen {
	pub(crate) fn header(&self, name: &str) -> Option<&str> {
		self.headers
			.iter()
			.find(|(key, _)| key == name)
			.map(|(_, value)| value.as_str())
	}
}

#[derive(Clone)]
pub(crate) struct Answer {
	pub status: u16,
	pub headers: Vec<(&'static str, String)>,
	pub body: Vec<u8>,
	pub withheld: bool,
}

impl Answer {
	pub(crate) fn new(status: u16, body: impl Into<Vec<u8>>) -> Answer {
		Answer {
			status,
			headers: Vec::new(),
			body: body.into(),
			withheld: false,
		}
	}

	pub(crate) fn never() -> Answer {
		Answer {
			withheld: true,
			..Answer::new(200, "")
		}
	}

	pub(crate) fn with(mut self, name: &'static str, value: &str) -> Answer {
		self.headers.push((name, value.to_owned()));
		self
	}
}

pub(crate) type Handler =
	Arc<dyn Fn(&Seen, &[u8; 32]) -> Answer + Send + Sync + 'static>;

pub(crate) fn ca_false() -> X509Extension {
	BasicConstraints::new().critical().build().unwrap()
}

pub(crate) fn digital_signature() -> X509Extension {
	KeyUsage::new()
		.critical()
		.digital_signature()
		.build()
		.unwrap()
}

pub(crate) fn server_auth() -> X509Extension {
	ExtendedKeyUsage::new().server_auth().build().unwrap()
}

pub(crate) fn names(
	add: impl FnOnce(&mut SubjectAlternativeName),
) -> X509Extension {
	let mut names = SubjectAlternativeName::new();
	add(&mut names);
	let builder = X509Builder::new().unwrap();
	names.build(&builder.x509v3_context(None, None)).unwrap()
}

pub(crate) fn localhost_only() -> X509Extension {
	names(|names| {
		names.dns("localhost");
	})
}

pub(crate) struct ServerLeaf {
	pub valid: (i64, i64),
	pub signer: Option<PKey<Private>>,
	pub extensions: Vec<X509Extension>,
}

impl Default for ServerLeaf {
	fn default() -> Self {
		let starts = now() - 3600;
		ServerLeaf {
			valid: (starts, starts + 14 * DAY),
			signer: None,
			extensions: vec![
				digital_signature(),
				server_auth(),
				ca_false(),
				localhost_only(),
			],
		}
	}
}

impl ServerLeaf {
	pub(crate) fn replacing(
		replaced: X509Extension,
		at: ProfileExtension,
	) -> ServerLeaf {
		let mut leaf = ServerLeaf::default();
		leaf.extensions[at as usize] = replaced;
		leaf
	}

	pub(crate) fn without(at: ProfileExtension) -> ServerLeaf {
		let mut leaf = ServerLeaf::default();
		leaf.extensions.remove(at as usize);
		leaf
	}

	pub(crate) fn adding(extension: X509Extension) -> ServerLeaf {
		let mut leaf = ServerLeaf::default();
		leaf.extensions.push(extension);
		leaf
	}

	pub(crate) fn issue(self, key: &PKey<Private>) -> X509 {
		let mut name = X509NameBuilder::new().unwrap();
		name.append_entry_by_nid(Nid::COMMONNAME, "push").unwrap();
		let name = name.build();
		let mut builder = X509Builder::new().unwrap();
		builder.set_version(2).unwrap();
		let serial = BigNum::from_u32(1).unwrap().to_asn1_integer().unwrap();
		builder.set_serial_number(&serial).unwrap();
		builder.set_subject_name(&name).unwrap();
		builder.set_issuer_name(&name).unwrap();
		builder.set_pubkey(key).unwrap();
		builder
			.set_not_before(&Asn1Time::from_unix(self.valid.0 as _).unwrap())
			.unwrap();
		builder
			.set_not_after(&Asn1Time::from_unix(self.valid.1 as _).unwrap())
			.unwrap();
		for extension in self.extensions {
			builder.append_extension(extension).unwrap();
		}
		builder
			.sign(self.signer.as_ref().unwrap_or(key), MessageDigest::sha256())
			.unwrap();
		builder.build()
	}
}

#[derive(Clone, Copy)]
pub(crate) enum ProfileExtension {
	KeyUsage,
	ExtendedKeyUsage,
	BasicConstraints,
	SubjectAltName,
}

pub(crate) struct Identity {
	key: PKey<Private>,
	certificate: X509,
	extra_chain: Vec<X509>,
	signing_key: Option<PKey<Private>>,
	oldest: SslVersion,
	newest: SslVersion,
}

impl Identity {
	fn of(key: PKey<Private>, certificate: X509) -> Identity {
		Identity {
			key,
			certificate,
			extra_chain: Vec::new(),
			signing_key: None,
			oldest: SslVersion::TLS1_2,
			newest: SslVersion::TLS1_3,
		}
	}

	pub(crate) fn speaking_at_most(mut self, newest: SslVersion) -> Identity {
		self.oldest = SslVersion::TLS1;
		self.newest = newest;
		self
	}

	pub(crate) fn speaking_only(mut self, version: SslVersion) -> Identity {
		self.oldest = version;
		self.newest = version;
		self
	}

	pub(crate) fn official() -> Identity {
		Identity::leaf(ServerLeaf::default())
	}

	pub(crate) fn leaf(leaf: ServerLeaf) -> Identity {
		let key = ec_key();
		let certificate = leaf.issue(&key);
		Identity::of(key, certificate)
	}

	pub(crate) fn followed_by(mut self, certificate: X509) -> Identity {
		self.extra_chain.push(certificate);
		self
	}

	pub(crate) fn signing_with(mut self, key: PKey<Private>) -> Identity {
		self.signing_key = Some(key);
		self
	}

	pub(crate) fn signing_with_its_own_key(mut self) -> Identity {
		self.signing_key = Some(self.key.clone());
		self
	}

	pub(crate) fn web_pki() -> Identity {
		let (root, root_key) = web_root();
		let key = ec_key();
		let certificate = issue(Issue {
			issuer: Some((root, root_key)),
			dns: &["localhost"],
			..Issue::new("localhost", &key)
		});
		Identity::of(key, certificate)
	}

	pub(crate) fn emulator_host() -> Identity {
		let (root, root_key) = local_ca();
		let key = ec_key();
		let certificate = issue(Issue {
			issuer: Some((root, root_key)),
			ips: &["10.0.2.2", "127.0.0.1"],
			..Issue::new("fcm-relay e2e", &key)
		});
		Identity::of(key, certificate)
	}

	pub(crate) fn certificate(&self) -> &X509 {
		&self.certificate
	}

	pub(crate) fn spki_sha256(&self) -> [u8; 32] {
		sha256(
			&self
				.certificate
				.public_key()
				.unwrap()
				.public_key_to_der()
				.unwrap(),
		)
	}

	fn acceptor(&self) -> SslAcceptor {
		let mut builder = if self.newest == SslVersion::TLS1_3 {
			SslAcceptor::mozilla_intermediate_v5(SslMethod::tls())
		} else {
			SslAcceptor::mozilla_intermediate(SslMethod::tls())
		}
		.unwrap();
		builder.set_min_proto_version(Some(self.oldest)).unwrap();
		builder.set_max_proto_version(Some(self.newest)).unwrap();
		builder.set_private_key(&self.key).unwrap();
		builder.set_certificate(&self.certificate).unwrap();
		for certificate in &self.extra_chain {
			builder.add_extra_chain_cert(certificate.clone()).unwrap();
		}
		if let Some(key) = &self.signing_key {
			builder.set_private_key_method(SigningKey(key.clone()));
		}
		builder.build()
	}
}

struct SigningKey(PKey<Private>);

impl PrivateKeyMethod for SigningKey {
	fn sign(
		&self,
		_: &mut SslRef,
		input: &[u8],
		algorithm: SslSignatureAlgorithm,
		output: &mut [u8],
	) -> Result<usize, PrivateKeyMethodError> {
		if algorithm != SslSignatureAlgorithm::ECDSA_SECP256R1_SHA256 {
			return Err(PrivateKeyMethodError::FAILURE);
		}
		Signer::new(MessageDigest::sha256(), &self.0)
			.and_then(|mut signer| signer.sign_oneshot(output, input))
			.map_err(|_| PrivateKeyMethodError::FAILURE)
	}

	fn decrypt(
		&self,
		_: &mut SslRef,
		_: &[u8],
		_: &mut [u8],
	) -> Result<usize, PrivateKeyMethodError> {
		Err(PrivateKeyMethodError::FAILURE)
	}

	fn complete(
		&self,
		_: &mut SslRef,
		_: &mut [u8],
	) -> Result<usize, PrivateKeyMethodError> {
		Err(PrivateKeyMethodError::FAILURE)
	}
}

type Authority = (X509, PKey<Private>);

fn authority(subject: &str) -> Authority {
	let key = ec_key();
	let root = issue(Issue {
		authority: true,
		..Issue::new(subject, &key)
	});
	(root, key)
}

pub(crate) fn web_root() -> (&'static X509, &'static PKey<Private>) {
	static ROOT: OnceLock<Authority> = OnceLock::new();
	let (root, key) = ROOT.get_or_init(|| authority("Test Web Root"));
	(root, key)
}

pub(crate) fn local_ca() -> (&'static X509, &'static PKey<Private>) {
	static ROOT: OnceLock<Authority> = OnceLock::new();
	let (root, key) = ROOT.get_or_init(|| authority("Test Emulator CA"));
	(root, key)
}

pub(crate) struct MockServer {
	pub port: u16,
	log: Arc<Mutex<Vec<Seen>>>,
}

impl MockServer {
	pub(crate) async fn start(
		identities: Vec<Identity>,
		handler: Handler,
	) -> MockServer {
		MockServer::accepting(usize::MAX, identities, handler).await
	}

	pub(crate) async fn accepting(
		connections: usize,
		identities: Vec<Identity>,
		handler: Handler,
	) -> MockServer {
		let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
		let port = listener.local_addr().unwrap().port();
		let log = Arc::new(Mutex::new(Vec::new()));
		let served = log.clone();
		tokio::spawn(async move {
			let mut connection = 0;
			while connection < connections {
				let Ok((tcp, _)) = listener.accept().await else {
					return;
				};
				let identity =
					&identities[connection.min(identities.len() - 1)];
				let acceptor = identity.acceptor();
				let spki = identity.spki_sha256();
				let handler = handler.clone();
				let log = served.clone();
				let index = connection;
				connection += 1;
				tokio::spawn(async move {
					let Ok(tls) = tokio_boring2::accept(&acceptor, tcp).await
					else {
						return;
					};
					let service =
						service_fn(move |request: Request<Incoming>| {
							let handler = handler.clone();
							let log = log.clone();
							async move {
								let (parts, body) = request.into_parts();
								let seen = Seen {
									connection: index,
									method: parts.method.to_string(),
									path: parts.uri.to_string(),
									headers: parts
										.headers
										.iter()
										.map(|(name, value)| {
											(
												name.to_string(),
												value
													.to_str()
													.unwrap()
													.to_owned(),
											)
										})
										.collect(),
									body: body
										.collect()
										.await
										.unwrap()
										.to_bytes()
										.to_vec(),
								};
								let answer = handler(&seen, &spki);
								log.lock().unwrap().push(seen);
								if answer.withheld {
									pending::<()>().await;
								}
								let mut response =
									Response::builder().status(answer.status);
								for (name, value) in answer.headers {
									response = response.header(name, value);
								}
								Ok::<_, Infallible>(
									response
										.body(Full::new(Bytes::from(
											answer.body,
										)))
										.unwrap(),
								)
							}
						});
					let _ = http1::Builder::new()
						.serve_connection(TokioIo::new(tls), service)
						.await;
				});
			}
		});
		MockServer { port, log }
	}

	pub(crate) fn url(&self) -> String {
		format!("https://localhost:{}", self.port)
	}

	pub(crate) fn seen(&self) -> Vec<Seen> {
		self.log.lock().unwrap().clone()
	}

	pub(crate) fn paths(&self) -> Vec<String> {
		self.seen().into_iter().map(|seen| seen.path).collect()
	}
}

pub(crate) struct Attesting {
	pub digest: &'static str,
	pub keys: Value,
	pub keys_nonce: String,
	pub alarm: Value,
	pub pinned_spki: Option<[u8; 32]>,
	pub shape: fn(Claims<'_>) -> Value,
	pub edit: fn(&mut Value),
	pub mint: fn(&Value) -> String,
}

impl Default for Attesting {
	fn default() -> Self {
		Attesting {
			digest: DIGEST,
			keys: json!({"relayKey": RELAY_KEY, "vapidKey": VAPID_KEY}),
			keys_nonce: KEYS_NONCE.to_owned(),
			alarm: Value::Null,
			pinned_spki: None,
			shape: claims,
			edit: |_| {},
			mint: token,
		}
	}
}

impl Attesting {
	pub(crate) fn with_keys(keys: &ServerKeys) -> Attesting {
		Attesting {
			keys: json!({
				"relayKey": keys.relay_key.hex(),
				"vapidKey": keys.vapid_key.base64url(),
			}),
			keys_nonce: crate::attestation::keys_nonce(keys),
			..Attesting::default()
		}
	}

	pub(crate) fn answer(
		&self,
		seen: &Seen,
		spki: &[u8; 32],
	) -> Option<Answer> {
		match seen.path.as_str() {
			"/v1/attestation" => {
				let audience = format!("https://{}", seen.header("host")?);
				let spki = self.pinned_spki.as_ref().unwrap_or(spki);
				let mut claims = (self.shape)(Claims {
					audience: &audience,
					tls_nonce: crate::attestation::tls_nonce(spki),
					keys_nonce: &self.keys_nonce,
					digest: self.digest,
					..Claims::default()
				});
				(self.edit)(&mut claims);
				Some(Answer::new(200, (self.mint)(&claims)))
			}
			"/v1/keys" => Some(Answer::new(200, self.keys.to_string())),
			"/v1/status" => Some(Answer::new(
				200,
				json!({"enrollments": 10, "alarm": self.alarm}).to_string(),
			)),
			_ => None,
		}
	}
}

pub(crate) fn official_client(
	url: &str,
	approved_digests: &[&str],
) -> PushClient {
	official_client_from(url, approved_digests, 0)
}

pub(crate) fn official_client_from(
	url: &str,
	approved_digests: &[&str],
	tokens_from: i64,
) -> PushClient {
	let root = hex(&root_sha256());
	PushClient::unbound(&ServerConfig {
		url,
		anchors: Anchors::Official(OfficialAnchors {
			attestation_root_sha256: &root,
			approved_digests,
			tokens_from,
			project_id: PROJECT,
		}),
	})
	.unwrap()
}

pub(crate) fn custom_anchors<'a>(
	relay_key: &'a str,
	vapid_key: &'a str,
) -> CustomAnchors<'a> {
	CustomAnchors {
		relay_key,
		vapid_key,
		#[cfg(feature = "e2e-root")]
		extra_root: None,
	}
}

pub(crate) fn custom_client(url: &str) -> PushClient {
	PushClient::new(&ServerConfig {
		url,
		anchors: Anchors::Custom(custom_anchors(RELAY_KEY, VAPID_KEY)),
	})
	.unwrap()
	.trusting(vec![web_root().0.clone()])
}
