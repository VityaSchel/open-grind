use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::env::VarError;
use std::ffi::OsString;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use boring2::bn::{BigNum, BigNumContext};
use boring2::derive::Deriver;
use boring2::ec::{EcGroup, EcKey, EcPoint, PointConversionForm};
use boring2::ecdsa::EcdsaSig;
use boring2::hash::hmac_sha256;
use boring2::nid::Nid;
use boring2::pkey::{PKey, Private};
use boring2::sha::Sha256;
use boring2::symm::{encrypt_aead, Cipher};
use bytes::Bytes;
use http::{Request, Response};
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use relay_protocol::{generate_keys, RelayKey};
use serde_json::{json, Value};
use tokio::net::TcpListener;

use super::super::{json_answer, CODE, FCM_TOKEN};
use super::{
	proof_code, records, Checked, Compat, ADDRESS, CONTROL, IMAGE_DIGEST,
	OFFICIAL_URL, PROJECT_ID, REGISTRATION, ROOT_SHA256, STOP, TOKENS_FROM,
};
use crate::client::PushClient;
use crate::config::{Anchors, ServerConfig};
use crate::test_support::{
	custom_anchors, hex, names, now, root_sha256, Answer, Attesting, Identity,
	MockServer, ProfileExtension, Seen, ServerLeaf, DIGEST, PROJECT, RELAY_KEY,
	VAPID_KEY,
};

const FOREIGN_SCALAR: u32 = 2;
const RELAY_SCALAR: u32 = 1;
const SALT: [u8; 16] = [7; 16];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Flaw {
	None,
	NoProof,
	ForeignProof,
	StaleProof,
	NotAProof,
	NoFakeGoogle,
	RefusingGoogle,
	TokenChanges,
	KeepsRecords,
	KnowsEveryRecord,
	NoRotation,
	MovesOpenConnections,
	Unavailable,
	CapturesOnItsOwn,
	ForgetsPushes,
}

struct Relay {
	flaw: Flaw,
	pending: BTreeSet<String>,
	enrolled: BTreeSet<String>,
	captured: BTreeMap<String, Vec<Value>>,
	stops: usize,
	newest_connection: usize,
	moved: Option<usize>,
}

fn signing_key(scalar: u32) -> EcKey<Private> {
	let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
	let context = BigNumContext::new().unwrap();
	let scalar = BigNum::from_u32(scalar).unwrap();
	let mut point = EcPoint::new(&group).unwrap();
	point.mul_generator(&group, &scalar, &context).unwrap();
	EcKey::from_private_components(&group, &scalar, &point).unwrap()
}

fn signed(json: &Value, scalar: u32) -> Vec<u8> {
	let json = json.to_string().into_bytes();
	let mut digest = Sha256::new();
	digest.update(b"open-grind envelope v1\0");
	digest.update(&json);
	let signature =
		EcdsaSig::sign(&digest.finish(), &signing_key(scalar)).unwrap();
	[
		json,
		signature.r().to_vec_padded(32).unwrap(),
		signature.s().to_vec_padded(32).unwrap(),
	]
	.concat()
}

fn sealed(plaintext: &[u8], p256dh: &str, auth: &str) -> Vec<u8> {
	let group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
	let mut context = BigNumContext::new().unwrap();
	let receiver = URL_SAFE_NO_PAD.decode(p256dh).unwrap();
	let point = EcPoint::from_bytes(&group, &receiver, &mut context).unwrap();
	let peer =
		PKey::from_ec_key(EcKey::from_public_key(&group, &point).unwrap())
			.unwrap();
	let sender = EcKey::generate(&group).unwrap();
	let sender_public = sender
		.public_key()
		.to_bytes(&group, PointConversionForm::UNCOMPRESSED, &mut context)
		.unwrap();
	let sender = PKey::from_ec_key(sender).unwrap();
	let mut deriver = Deriver::new(&sender).unwrap();
	deriver.set_peer(&peer).unwrap();
	let shared = deriver.derive_to_vec().unwrap();
	let expand = |key: &[u8], info: &[&[u8]]| {
		hmac_sha256(key, &[&info.concat()[..], &[1]].concat()).unwrap()
	};
	let key_secret =
		hmac_sha256(&URL_SAFE_NO_PAD.decode(auth).unwrap(), &shared).unwrap();
	let ikm = expand(
		&key_secret,
		&[b"WebPush: info\0", &receiver, &sender_public],
	);
	let secret = hmac_sha256(&SALT, &ikm).unwrap();
	let key = expand(&secret, &[b"Content-Encoding: aes128gcm\0"]);
	let nonce = expand(&secret, &[b"Content-Encoding: nonce\0"]);
	let mut tag = [0u8; 16];
	let ciphertext = encrypt_aead(
		Cipher::aes_128_gcm(),
		&key[..16],
		Some(&nonce[..12]),
		&[],
		&[plaintext, &[2]].concat(),
		&mut tag,
	)
	.unwrap();
	[
		&SALT[..],
		&4096u32.to_be_bytes(),
		&[65],
		&sender_public,
		&ciphertext,
		&tag,
	]
	.concat()
}

fn payload(record: &[u8]) -> Value {
	json!({
		"aps": {
			"alert": {"loc-key": "PUSH_FALLBACK"},
			"interruption-level": "passive",
			"mutable-content": 1,
		},
		"c": STANDARD.encode(record),
	})
}

impl Relay {
	fn push(&self, p256dh: &str, auth: &str) -> Value {
		let ts = match self.flaw {
			Flaw::StaleProof => now() - 7 * 86_400,
			_ => now(),
		};
		let message = match self.flaw {
			Flaw::NotAProof => json!({"type": "reenroll", "ts": ts}),
			_ => json!({"type": "proof", "ts": ts, "code": CODE}),
		};
		let scalar = match self.flaw {
			Flaw::ForeignProof => FOREIGN_SCALAR,
			_ => RELAY_SCALAR,
		};
		payload(&sealed(&signed(&message, scalar), p256dh, auth))
	}

	fn post(&mut self, seen: &Seen) -> Answer {
		let body: Value =
			serde_json::from_slice(&seen.body).unwrap_or_default();
		let text = |pointer: &str| {
			body.pointer(pointer)
				.and_then(Value::as_str)
				.unwrap_or_default()
				.to_owned()
		};
		let (p256dh, auth) = (text("/p256dh"), text("/auth"));
		let gone = || json_answer(404, json!({"error": "gone"}));
		match seen.path.as_str() {
			"/v1/enroll" => {
				if self.flaw != Flaw::NoProof {
					let push = self.push(&p256dh, &auth);
					self.captured
						.entry(text("/to/apns"))
						.or_default()
						.push(push);
				}
				self.pending.insert(p256dh);
				json_answer(202, json!({}))
			}
			"/v1/confirm"
				if text("/code") == CODE && self.pending.remove(&p256dh) =>
			{
				self.enrolled.insert(p256dh);
				match self.flaw {
					Flaw::NoFakeGoogle | Flaw::RefusingGoogle => {
						json_answer(202, json!({"state": "registering"}))
					}
					_ => json_answer(201, json!({"fcmToken": FCM_TOKEN})),
				}
			}
			"/v1/confirm" => json_answer(403, json!({"error": "credential"})),
			"/v1/lookup"
				if self.flaw != Flaw::KnowsEveryRecord
					&& !self.enrolled.contains(&p256dh) =>
			{
				gone()
			}
			"/v1/lookup" => match self.flaw {
				Flaw::NoFakeGoogle => {
					json_answer(200, json!({"state": "registering"}))
				}
				Flaw::RefusingGoogle => {
					json_answer(200, json!({"state": "rejected"}))
				}
				Flaw::TokenChanges => json_answer(
					200,
					json!({"state": "ready", "fcmToken": "other:token"}),
				),
				_ => json_answer(
					200,
					json!({"state": "ready", "fcmToken": FCM_TOKEN}),
				),
			},
			"/v1/unenroll" => {
				if self.flaw != Flaw::KeepsRecords {
					self.enrolled.remove(&p256dh);
				}
				Answer::new(204, "")
			}
			_ => gone(),
		}
	}

	fn control(&mut self, method: &str, path: &str) -> (u16, String) {
		match (method, path) {
			("POST", "/rotate") => {
				if self.flaw == Flaw::MovesOpenConnections {
					self.moved = Some(self.newest_connection);
				}
				(204, String::new())
			}
			("POST", "/stop") => {
				self.stops += 1;
				(204, String::new())
			}
			("GET", path) => {
				let Some(apns) = path.strip_prefix("/captured?apns=") else {
					return (404, String::new());
				};
				let mut captured =
					self.captured.get(apns).cloned().unwrap_or_default();
				match self.flaw {
					Flaw::CapturesOnItsOwn => captured.push(payload(b"push")),
					Flaw::ForgetsPushes => captured.clear(),
					_ => {}
				}
				(200, Value::Array(captured).to_string())
			}
			_ => (404, String::new()),
		}
	}
}

async fn control_port(relay: Arc<Mutex<Relay>>) -> SocketAddr {
	let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
	let address = listener.local_addr().unwrap();
	tokio::spawn(async move {
		while let Ok((tcp, _)) = listener.accept().await {
			let relay = relay.clone();
			let service = service_fn(move |request: Request<Incoming>| {
				let (status, body) = relay.lock().unwrap().control(
					request.method().as_str(),
					&request.uri().to_string(),
				);
				let answer = Response::builder()
					.status(status)
					.body(Full::new(Bytes::from(body)))
					.unwrap();
				async move { Ok::<_, Infallible>(answer) }
			});
			tokio::spawn(
				http1::Builder::new()
					.serve_connection(TokioIo::new(tcp), service),
			);
		}
	});
	address
}

struct Mocked {
	compat: Compat,
	relay: Arc<Mutex<Relay>>,
	server: MockServer,
}

async fn mocked(flaw: Flaw) -> Mocked {
	let relay = Arc::new(Mutex::new(Relay {
		flaw,
		pending: BTreeSet::new(),
		enrolled: BTreeSet::new(),
		captured: BTreeMap::new(),
		stops: 0,
		newest_connection: 0,
		moved: None,
	}));
	let identities = if flaw == Flaw::NoRotation { 1 } else { 16 };
	let served = relay.clone();
	let server = MockServer::start(
		(0..identities)
			.map(|_| {
				Identity::leaf(ServerLeaf::replacing(
					names(|names| {
						names.dns("push.opengrind.org");
					}),
					ProfileExtension::SubjectAltName,
				))
			})
			.collect(),
		Arc::new(move |seen, spki| {
			let mut relay = served.lock().unwrap();
			if relay.flaw == Flaw::Unavailable {
				return Answer::new(503, "");
			}
			relay.newest_connection =
				relay.newest_connection.max(seen.connection);
			let moved =
				relay.moved.is_some_and(|newest| seen.connection <= newest);
			let attesting = Attesting {
				pinned_spki: moved.then_some([9; 32]),
				..Attesting::default()
			};
			attesting
				.answer(seen, spki)
				.unwrap_or_else(|| relay.post(seen))
		}),
	)
	.await;
	let compat = Compat {
		address: SocketAddr::from(([127, 0, 0, 1], server.port)),
		control: control_port(relay.clone()).await,
		root_sha256: hex(&root_sha256()),
		digest: DIGEST.to_owned(),
		project: PROJECT.to_owned(),
		tokens_from: now(),
		stop: false,
		registration: Duration::from_millis(300),
	};
	Mocked {
		compat,
		relay,
		server,
	}
}

fn fault(outcome: Checked) -> String {
	outcome.expect_err("the flaw went unnoticed")
}

#[tokio::test]
async fn the_whole_run_passes_against_a_sound_relay() {
	let mocked = mocked(Flaw::None).await;
	assert_eq!(mocked.compat.run().await, Ok(()));
	let seen = mocked.server.seen();
	for path in ["/v1/enroll", "/v1/confirm", "/v1/lookup", "/v1/unenroll"] {
		assert!(seen.iter().any(|seen| seen.path == path), "{path}");
	}
	assert_eq!(
		seen.iter().filter(|seen| seen.path == "/v1/enroll").count(),
		2
	);
	for seen in seen {
		assert_eq!(seen.header("host"), Some("push.opengrind.org"));
	}
}

#[tokio::test]
async fn the_whole_run_passes_when_rotating_moves_open_connections() {
	let mocked = mocked(Flaw::MovesOpenConnections).await;
	assert_eq!(mocked.compat.run().await, Ok(()));
	assert_eq!(
		mocked.compat.rotation().await,
		Ok("and the open connection failed its TLS binding once")
	);
}

#[tokio::test]
async fn a_relay_that_does_nothing_fails_the_run_at_the_step_it_skips() {
	for (flaw, expected) in [
		(
			Flaw::NoProof,
			"enrolling sent 0 pushes instead of one proof",
		),
		(Flaw::ForgetsPushes, "enrolling sent 0 pushes"),
		(Flaw::ForeignProof, "not signed by the attested relay key"),
		(Flaw::StaleProof, "the proof is not fresh"),
		(Flaw::NotAProof, "the push is not a proof"),
		(Flaw::NoFakeGoogle, "it has no working fake Google"),
		(Flaw::RefusingGoogle, "lookup says rejected"),
		(
			Flaw::TokenChanges,
			"confirm and lookup name different tokens",
		),
		(Flaw::KeepsRecords, "a lookup after unenrolling is not Gone"),
		(
			Flaw::NoRotation,
			"a connection opened after rotating has the old certificate",
		),
		(
			Flaw::CapturesOnItsOwn,
			"a push was captured before enrolling",
		),
		(
			Flaw::KnowsEveryRecord,
			"a lookup before enrolling is not Gone",
		),
		(Flaw::Unavailable, "enrollment: keys: "),
	] {
		let mocked = mocked(flaw).await;
		let fault = fault(mocked.compat.run().await);
		assert!(fault.contains(expected), "{fault}");
	}
}

#[tokio::test]
async fn a_push_captured_for_a_refused_enrollment_is_noticed() {
	let noticed = mocked(Flaw::CapturesOnItsOwn).await;
	let received = fault(noticed.compat.refusals().await);
	assert!(
		received.contains("captured for the refused enrollment"),
		"{received}"
	);
	let blind = mocked(Flaw::ForgetsPushes).await;
	let unproven = fault(blind.compat.refusals().await);
	assert!(unproven.contains("the refusals show nothing"), "{unproven}");
}

#[tokio::test]
async fn a_refusal_of_another_class_is_noticed() {
	let mocked = mocked(Flaw::Unavailable).await;
	let other = fault(mocked.compat.refusals().await);
	assert!(
		other.starts_with("another root: ")
			&& other.contains("Unavailable")
			&& other.contains("instead of Transient(Gate(AttestationRoot))"),
		"{other}"
	);
}

#[tokio::test]
async fn refused_clients_post_nothing() {
	let mocked = mocked(Flaw::None).await;
	assert_eq!(mocked.compat.refusals().await, Ok(()));
	let posts = |connection: usize| {
		mocked
			.server
			.seen()
			.iter()
			.filter(|seen| {
				seen.connection == connection && seen.method == "POST"
			})
			.count()
	};
	assert_eq!([0, 1, 2, 3, 4].map(posts), [0, 0, 0, 0, 1]);
}

#[tokio::test]
async fn a_silent_control_port_is_a_fault() {
	let mut mocked = mocked(Flaw::None).await;
	mocked.compat.control = SocketAddr::from(([127, 0, 0, 1], 1));
	let fault = fault(mocked.compat.run().await);
	assert!(
		fault.contains("the control port does not answer"),
		"{fault}"
	);
}

#[tokio::test]
async fn the_server_is_stopped_only_when_asked() {
	let mut mocked = mocked(Flaw::None).await;
	let stops = |mocked: &Mocked| mocked.relay.lock().unwrap().stops;
	assert_eq!(mocked.compat.stop_if_asked().await, Ok(()));
	assert_eq!(stops(&mocked), 0);
	mocked.compat.stop = true;
	assert_eq!(mocked.compat.stop_if_asked().await, Ok(()));
	assert_eq!(stops(&mocked), 1);
}

fn environment() -> BTreeMap<&'static str, String> {
	BTreeMap::from([
		(ADDRESS, "127.0.0.1:8443".to_owned()),
		(CONTROL, "127.0.0.1:8080".to_owned()),
		(ROOT_SHA256, "ab".repeat(32)),
		(IMAGE_DIGEST, DIGEST.to_owned()),
		(PROJECT_ID, PROJECT.to_owned()),
		(TOKENS_FROM, "1795521600".to_owned()),
	])
}

fn read(environment: &BTreeMap<&'static str, String>) -> Checked<Compat> {
	Compat::read(|name| {
		environment.get(name).cloned().ok_or(VarError::NotPresent)
	})
}

fn refused(name: &'static str, value: &str) -> String {
	let mut environment = environment();
	environment.insert(name, value.to_owned());
	read(&environment).map(|_| ()).unwrap_err()
}

#[test]
fn a_complete_environment_is_read() {
	let compat = read(&environment()).unwrap_or_else(|fault| panic!("{fault}"));
	assert_eq!(compat.address.to_string(), "127.0.0.1:8443");
	assert_eq!(compat.control.to_string(), "127.0.0.1:8080");
	assert_eq!(compat.root_sha256, "ab".repeat(32));
	assert_eq!(compat.digest, DIGEST);
	assert_eq!(compat.project, PROJECT);
	assert_eq!(compat.tokens_from, 1_795_521_600);
	assert_eq!(compat.registration, REGISTRATION);
	assert!(!compat.stop);
	assert!(compat.client().is_ok());
}

#[test]
fn every_missing_variable_is_a_fault() {
	for name in environment().into_keys() {
		let mut environment = environment();
		environment.remove(name);
		assert_eq!(
			read(&environment).map(|_| ()),
			Err(format!("{name} is missing"))
		);
	}
	let none = BTreeMap::new();
	assert_eq!(
		read(&none).map(|_| ()),
		Err(format!("{ADDRESS} is missing"))
	);
}

#[test]
fn every_malformed_variable_is_a_fault() {
	let cases: [(&'static str, &[&str]); 7] = [
		(ADDRESS, &["", "localhost:8443", "127.0.0.1", "127.0.0.1:0"]),
		(
			CONTROL,
			&["", "http://127.0.0.1:1", ":80", "127.0.0.1:99999"],
		),
		(ROOT_SHA256, &["", "ab", &"zz".repeat(32), &"ab".repeat(33)]),
		(IMAGE_DIGEST, &["", "latest", &DIGEST.to_uppercase()]),
		(PROJECT_ID, &["", " "]),
		(TOKENS_FROM, &["", "0", "-1", "soon", "1.5"]),
		(STOP, &["", "yes", "true", "2"]),
	];
	for (name, values) in cases {
		for value in values {
			assert_eq!(
				refused(name, value),
				format!("{name} is malformed"),
				"{value}"
			);
		}
	}
	let unreadable = Compat::read(|_| {
		Err(VarError::NotUnicode(OsString::from("127.0.0.1:8443")))
	});
	assert_eq!(
		unreadable.map(|_| ()),
		Err(format!("{ADDRESS} is malformed"))
	);
}

#[test]
fn only_loopback_addresses_are_accepted() {
	for name in [ADDRESS, CONTROL] {
		for address in [
			"0.0.0.0:8443",
			"10.0.2.2:8443",
			"192.168.1.2:8443",
			"203.0.113.7:443",
			"128.0.0.1:8443",
			"[::]:8443",
			"[2001:db8::1]:443",
			"[::ffff:127.0.0.1]:8443",
		] {
			assert_eq!(
				refused(name, address),
				format!("{name} is not a loopback address"),
				"{address}"
			);
		}
		for address in ["127.0.0.1:8443", "127.9.9.9:8443", "[::1]:8443"] {
			let mut environment = environment();
			environment.insert(name, address.to_owned());
			assert!(read(&environment).is_ok(), "{address}");
		}
	}
}

#[test]
#[should_panic(expected = "only loopback is dialed")]
fn the_dial_seam_itself_refuses_other_addresses() {
	PushClient::new(&ServerConfig {
		url: OFFICIAL_URL,
		anchors: Anchors::Custom(custom_anchors(RELAY_KEY, VAPID_KEY)),
	})
	.unwrap()
	.dialing("203.0.113.7:443".parse().unwrap());
}

#[test]
fn stopping_is_asked_for_by_one_value() {
	let asked = |value: &str| {
		let mut environment = environment();
		environment.insert(STOP, value.to_owned());
		read(&environment).map(|compat| compat.stop)
	};
	assert_eq!(asked("1"), Ok(true));
	assert_eq!(asked("0"), Ok(false));
}

#[test]
fn captured_records_are_read_oldest_first() {
	assert_eq!(records(b"[]"), Ok(vec![]));
	let captured =
		json!([payload(&[0xfb, 0xff]), payload(b"second")]).to_string();
	assert!(captured.contains("+/8="));
	assert_eq!(
		records(captured.as_bytes()),
		Ok(vec![vec![0xfb, 0xff], b"second".to_vec()])
	);
}

#[test]
fn captured_pushes_without_a_record_are_a_fault() {
	for captured in ["", "{}", "null", "<html>"] {
		assert_eq!(
			records(captured.as_bytes()),
			Err("the captured pushes are not a JSON array".to_owned())
		);
	}
	for push in [
		json!({"aps": {}}),
		json!({"c": 7}),
		json!({"c": "-_8"}),
		json!({"c": "+/8"}),
		json!("c"),
		Value::Null,
	] {
		let captured = json!([payload(b"first"), push]).to_string();
		assert_eq!(
			records(captured.as_bytes()),
			Err("a captured push has no base64 record in c".to_owned())
		);
	}
}

#[test]
fn a_proof_for_other_keys_does_not_decrypt() {
	let keys = generate_keys().unwrap();
	let others = generate_keys().unwrap();
	let relay_key = RelayKey::from_hex(RELAY_KEY).unwrap();
	let proof = signed(
		&json!({"type": "proof", "ts": now(), "code": CODE}),
		RELAY_SCALAR,
	);
	let record = sealed(&proof, &keys.p256dh(), &keys.auth());
	assert_eq!(proof_code(&record, &keys, &relay_key).as_deref(), Ok(CODE));
	assert_eq!(
		proof_code(&record, &others, &relay_key),
		Err("the push does not decrypt: record failed authentication"
			.to_owned())
	);
}

#[tokio::test]
async fn no_fault_names_a_secret() {
	for flaw in [
		Flaw::ForeignProof,
		Flaw::StaleProof,
		Flaw::NoFakeGoogle,
		Flaw::TokenChanges,
		Flaw::KeepsRecords,
	] {
		let mocked = mocked(flaw).await;
		let fault = fault(mocked.compat.run().await);
		let relay = mocked.relay.lock().unwrap();
		let apns = relay.captured.keys();
		let keys = relay.pending.iter().chain(&relay.enrolled);
		for secret in apns.chain(keys) {
			assert!(!fault.contains(secret.as_str()), "{fault}");
		}
		for secret in [CODE, FCM_TOKEN, "other:token"] {
			assert!(!fault.contains(secret), "{fault}");
		}
	}
}
