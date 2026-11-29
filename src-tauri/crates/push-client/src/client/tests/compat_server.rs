use std::env::VarError;
use std::net::SocketAddr;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use boring2::rand::rand_bytes;
use bytes::Bytes;
use http::header::HOST;
use http::{Method, Request, StatusCode};
use http_body_util::{BodyExt, Empty, Limited};
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use relay_protocol::{
	generate_keys, is_fresh, open_aes128gcm, Credential, RelayKey,
	RelayMessage, SignedEnvelope, UaKeys,
};
use serde_json::Value;
use tokio::net::TcpStream;
use tokio::time::{sleep, timeout, Instant};

use super::{looking_up, PushClient};
use crate::config::{is_image_digest, Anchors, OfficialAnchors, ServerConfig};
use crate::error::{GateFailure, PushError, Transient, VerificationFailure};
use crate::test_support::{hex, now};
use crate::wire::{
	Confirm, Confirmation, Destination, Record, Registration, Subscription,
};

mod harness;

const OFFICIAL_URL: &str = "https://push.opengrind.org";
const ADDRESS: &str = "OG_COMPAT_ADDR";
const CONTROL: &str = "OG_COMPAT_CONTROL";
const ROOT_SHA256: &str = "OG_COMPAT_ROOT_SHA256";
const IMAGE_DIGEST: &str = "OG_COMPAT_DIGEST";
const PROJECT_ID: &str = "OG_COMPAT_PROJECT";
const TOKENS_FROM: &str = "OG_COMPAT_TOKENS_FROM";
const STOP: &str = "OG_COMPAT_STOP";
const HOUR: i64 = 3600;
const WHOLE_RUN: Duration = Duration::from_secs(180);
const CONTROL_ANSWER: Duration = Duration::from_secs(10);
const REGISTRATION: Duration = Duration::from_secs(30);
const MAX_CONTROL_BYTES: usize = 1024 * 1024;

type Checked<T = ()> = Result<T, String>;

#[derive(Clone)]
struct Compat {
	address: SocketAddr,
	control: SocketAddr,
	root_sha256: String,
	digest: String,
	project: String,
	tokens_from: i64,
	stop: bool,
	registration: Duration,
}

struct Enrolling {
	keys: UaKeys,
	apns: String,
	subscription: Subscription,
	record: Record,
}

#[tokio::test]
#[ignore = "needs a running compat-server and its OG_COMPAT_* variables"]
async fn this_client_and_the_servers_own_code_agree() {
	let compat = Compat::read(|name| std::env::var(name))
		.unwrap_or_else(|fault| panic!("{fault}"));
	let outcome = timeout(WHOLE_RUN, compat.run())
		.await
		.unwrap_or_else(|_| Err("the run did not finish in time".to_owned()));
	let stopped = compat.stop_if_asked().await;
	if let Err(fault) = outcome.and(stopped) {
		panic!("{fault}");
	}
}

fn ensure(holds: bool, fault: &str) -> Checked {
	if holds {
		Ok(())
	} else {
		Err(fault.to_owned())
	}
}

fn during(step: &'static str) -> impl Fn(PushError) -> String {
	move |error| format!("{step}: {error}")
}

fn loopback(name: &str, text: &str) -> Checked<SocketAddr> {
	let address: SocketAddr = text.parse().map_err(|_| malformed(name))?;
	ensure(
		address.ip().is_loopback(),
		&format!("{name} is not a loopback address"),
	)?;
	ensure(address.port() != 0, &malformed(name))?;
	Ok(address)
}

fn malformed(name: &str) -> String {
	format!("{name} is malformed")
}

fn is_sha256(text: &str) -> bool {
	text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn other_hex(text: &str) -> String {
	let (kept, last) = text.split_at(text.len() - 1);
	format!("{kept}{}", if last == "0" { "1" } else { "0" })
}

fn records(captured: &[u8]) -> Checked<Vec<Vec<u8>>> {
	let payloads: Vec<Value> = serde_json::from_slice(captured)
		.map_err(|_| "the captured pushes are not a JSON array".to_owned())?;
	payloads
		.iter()
		.map(|payload| {
			payload
				.get("c")
				.and_then(Value::as_str)
				.and_then(|record| STANDARD.decode(record).ok())
				.ok_or_else(|| {
					"a captured push has no base64 record in c".to_owned()
				})
		})
		.collect()
}

fn proof_code(
	record: &[u8],
	keys: &UaKeys,
	relay_key: &RelayKey,
) -> Checked<String> {
	let plaintext = open_aes128gcm(record, keys)
		.map_err(|error| format!("the push does not decrypt: {error}"))?;
	let envelope = SignedEnvelope::split(&plaintext)
		.ok_or("the push is not a signed envelope")?;
	ensure(
		envelope.verify(relay_key),
		"the push is not signed by the attested relay key",
	)?;
	match envelope.message() {
		Some(RelayMessage::Proof { ts, code }) if is_fresh(ts, now()) => {
			Ok(code)
		}
		Some(RelayMessage::Proof { .. }) => {
			Err("the proof is not fresh".to_owned())
		}
		_ => Err("the push is not a proof".to_owned()),
	}
}

async fn served_spki(client: &PushClient) -> Option<[u8; 32]> {
	client
		.connection
		.lock()
		.await
		.as_ref()
		.map(|connection| *connection.spki_sha256())
}

impl Enrolling {
	fn new() -> Checked<Enrolling> {
		let keys = generate_keys().ok_or("no keys could be generated")?;
		let mut device = [0u8; 32];
		rand_bytes(&mut device)
			.map_err(|_| "no token could be generated".to_owned())?;
		let apns = hex(&device);
		Ok(Enrolling {
			subscription: Subscription {
				to: Destination::Apns(apns.clone()),
				p256dh: keys.p256dh(),
				auth: keys.auth(),
			},
			record: Record {
				p256dh: keys.p256dh(),
				credential: Credential::Auth(keys.auth()),
			},
			keys,
			apns,
		})
	}
}

impl Compat {
	fn read(
		variable: impl Fn(&str) -> Result<String, VarError>,
	) -> Checked<Compat> {
		let read = |name: &str| match variable(name) {
			Ok(value) => Ok(value),
			Err(VarError::NotPresent) => Err(format!("{name} is missing")),
			Err(VarError::NotUnicode(_)) => Err(malformed(name)),
		};
		let valid = |name: &str, is_valid: fn(&str) -> bool| {
			read(name).and_then(|value| {
				ensure(is_valid(&value), &malformed(name))?;
				Ok(value)
			})
		};
		Ok(Compat {
			address: loopback(ADDRESS, &read(ADDRESS)?)?,
			control: loopback(CONTROL, &read(CONTROL)?)?,
			root_sha256: valid(ROOT_SHA256, is_sha256)?,
			digest: valid(IMAGE_DIGEST, is_image_digest)?,
			project: valid(PROJECT_ID, |project| !project.trim().is_empty())?,
			tokens_from: read(TOKENS_FROM)?
				.parse()
				.ok()
				.filter(|floor: &i64| *floor > 0)
				.ok_or_else(|| malformed(TOKENS_FROM))?,
			stop: match variable(STOP).as_deref() {
				Err(VarError::NotPresent) | Ok("0") => false,
				Ok("1") => true,
				_ => return Err(malformed(STOP)),
			},
			registration: REGISTRATION,
		})
	}

	fn client(&self) -> Checked<PushClient> {
		PushClient::unbound(&ServerConfig {
			url: OFFICIAL_URL,
			anchors: Anchors::Official(OfficialAnchors {
				attestation_root_sha256: &self.root_sha256,
				approved_digests: &[&self.digest],
				tokens_from: self.tokens_from,
				project_id: &self.project,
			}),
		})
		.map(|client| client.dialing(self.address))
		.map_err(|error| format!("the client could not be built: {error:?}"))
	}

	async fn control(
		&self,
		method: Method,
		path: &str,
	) -> Checked<(StatusCode, Bytes)> {
		let exchange = async {
			let tcp = TcpStream::connect(self.control).await.ok()?;
			let (mut sender, connection) =
				http1::handshake(TokioIo::new(tcp)).await.ok()?;
			tokio::spawn(connection);
			let request = Request::builder()
				.method(method)
				.uri(path)
				.header(HOST, self.control.to_string())
				.body(Empty::<Bytes>::new())
				.ok()?;
			let response = sender.send_request(request).await.ok()?;
			let status = response.status();
			let body = Limited::new(response.into_body(), MAX_CONTROL_BYTES)
				.collect()
				.await
				.ok()?;
			Some((status, body.to_bytes()))
		};
		timeout(CONTROL_ANSWER, exchange)
			.await
			.ok()
			.flatten()
			.ok_or_else(|| "the control port does not answer".to_owned())
	}

	async fn told(&self, path: &str) -> Checked {
		let (status, _) = self.control(Method::POST, path).await?;
		ensure(
			status == StatusCode::NO_CONTENT,
			&format!("POST {path} on the control port answered {status}"),
		)
	}

	async fn captured(&self, apns: &str) -> Checked<Vec<Vec<u8>>> {
		let path = format!("/captured?apns={apns}");
		let (status, body) = self.control(Method::GET, &path).await?;
		ensure(
			status == StatusCode::OK,
			&format!("GET /captured on the control port answered {status}"),
		)?;
		records(&body)
	}

	async fn stop_if_asked(&self) -> Checked {
		if self.stop {
			self.told("/stop").await
		} else {
			Ok(())
		}
	}

	async fn run(&self) -> Checked {
		self.enrollment()
			.await
			.map_err(|fault| format!("enrollment: {fault}"))?;
		println!("compat: enrollment passed");
		let rotated = self
			.rotation()
			.await
			.map_err(|fault| format!("rotation: {fault}"))?;
		println!("compat: rotation passed, {rotated}");
		self.refusals()
			.await
			.map_err(|fault| format!("refusals: {fault}"))?;
		println!(
			"compat: refusals passed, with no push captured for any of them; the control port lists no requests, so that nothing was posted is inferred"
		);
		Ok(())
	}

	async fn enrollment(&self) -> Checked {
		let client = self.client()?;
		let keys = client.keys().await.map_err(during("keys"))?;
		let enrolling = Enrolling::new()?;
		let Enrolling {
			subscription,
			record,
			apns,
			..
		} = &enrolling;
		ensure(
			self.captured(apns).await?.is_empty(),
			"a push was captured before enrolling",
		)?;
		ensure(
			client.lookup(looking_up(record)).await.outcome
				== Err(PushError::Gone),
			"a lookup before enrolling is not Gone",
		)?;
		client
			.enroll(subscription)
			.await
			.map_err(during("enroll"))?;
		let captured = self.captured(apns).await?;
		let [proof] = captured.as_slice() else {
			return Err(format!(
				"enrolling sent {} pushes instead of one proof",
				captured.len()
			));
		};
		let code = proof_code(proof, &enrolling.keys, &keys.relay_key)?;
		let confirmed = client
			.confirm(Confirm {
				subscription,
				code: &code,
			})
			.await
			.map_err(during("confirm"))?;
		let ready = self.ready(&client, record).await?;
		if let Confirmation::Token(token) = confirmed {
			ensure(token == ready, "confirm and lookup name different tokens")?;
		}
		client.unenroll(record).await.map_err(during("unenroll"))?;
		match client.lookup(looking_up(record)).await.outcome {
			Err(PushError::Gone) => Ok(()),
			other => Err(format!(
				"a lookup after unenrolling is not Gone: {other:?}"
			)),
		}
	}

	async fn ready(
		&self,
		client: &PushClient,
		record: &Record,
	) -> Checked<String> {
		let deadline = Instant::now() + self.registration;
		loop {
			match client.lookup(looking_up(record)).await.outcome {
				Ok(Registration::Ready(token)) => return Ok(token),
				Ok(Registration::Registering) if Instant::now() < deadline => {
					sleep(self.registration / 60).await;
				}
				Ok(Registration::Registering) => {
					return Err(format!(
						"lookup still says registering after {:?}: the server got no FCM token, so it has no working fake Google",
						self.registration
					));
				}
				Ok(Registration::Rejected) => {
					return Err(
						"lookup says rejected: the server's fake Google refused it"
							.to_owned(),
					);
				}
				Err(error) => return Err(during("lookup")(error)),
			}
		}
	}

	async fn rotation(&self) -> Checked<&'static str> {
		let client = self.client()?;
		client.keys().await.map_err(during("keys before"))?;
		let before = served_spki(&client)
			.await
			.ok_or("no connection stayed open before rotating")?;
		self.told("/rotate").await?;
		let rotated = match client.keys().await {
			Ok(_) => {
				ensure(
					served_spki(&client).await == Some(before),
					"the open connection was replaced without an error",
				)?;
				"and the open connection kept its own certificate and token"
			}
			Err(PushError::Transient(Transient::Gate(
				GateFailure::TlsBinding,
			))) => {
				ensure(
					served_spki(&client).await.is_none(),
					"a connection whose token moved on was kept",
				)?;
				client
					.keys()
					.await
					.map_err(during("keys after the open one failed"))?;
				ensure(
					served_spki(&client).await != Some(before),
					"the connection after a moved token has the old certificate",
				)?;
				"and the open connection failed its TLS binding once"
			}
			Err(error) => return Err(during("keys on the open one")(error)),
		};
		let fresh = self.client()?;
		fresh.keys().await.map_err(during("keys on a fresh one"))?;
		ensure(
			served_spki(&fresh)
				.await
				.is_some_and(|after| after != before),
			"a connection opened after rotating has the old certificate",
		)?;
		Ok(rotated)
	}

	async fn refusals(&self) -> Checked {
		let enrolling = Enrolling::new()?;
		let cases: [(&str, Compat, PushError); 4] = [
			(
				"another root",
				Compat {
					root_sha256: other_hex(&self.root_sha256),
					..self.clone()
				},
				GateFailure::AttestationRoot.into(),
			),
			(
				"another project",
				Compat {
					project: format!("{}-other", self.project),
					..self.clone()
				},
				GateFailure::ProjectId.into(),
			),
			(
				"a floor in the future",
				Compat {
					tokens_from: now() + HOUR,
					..self.clone()
				},
				GateFailure::BeforeFloor.into(),
			),
			(
				"an unlisted digest",
				Compat {
					digest: other_hex(&self.digest),
					..self.clone()
				},
				VerificationFailure::DigestNotAllowed.into(),
			),
		];
		for (case, compat, expected) in cases {
			let outcome =
				compat.client()?.enroll(&enrolling.subscription).await;
			ensure(
				outcome == Err(expected),
				&format!("{case}: {outcome:?} instead of {expected:?}"),
			)?;
			ensure(
				self.captured(&enrolling.apns).await?.is_empty(),
				&format!(
					"{case}: a push was captured for the refused enrollment"
				),
			)?;
		}
		self.client()?
			.enroll(&enrolling.subscription)
			.await
			.map_err(during("the same enrollment by a correct client"))?;
		ensure(
			self.captured(&enrolling.apns).await?.len() == 1,
			"an accepted enrollment is not captured, so the refusals show nothing",
		)
	}
}
