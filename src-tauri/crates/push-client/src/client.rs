#[cfg(test)]
use std::net::SocketAddr;
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(test)]
use boring2::x509::X509;
use bytes::Bytes;
use http::StatusCode;
use serde_json::Value;
use tokio::sync::Mutex;

use crate::attestation::{self, Gate};
use crate::config::{ConfigError, Endpoint, Official, ServerConfig, Trust};
use crate::error::{
	classify, transient, PushError, Transient, VerificationFailure,
};
use crate::keys::ServerKeys;
use crate::transport::{self, Connection, Limits, Reply};
use crate::wire::{
	self, Confirm, Confirmation, Lookup, Record, Registration, Subscription,
	Update,
};

const ATTESTATION_PATH: &str = "/v1/attestation";
const KEYS_PATH: &str = "/v1/keys";
const STATUS_PATH: &str = "/v1/status";
const ENROLL_PATH: &str = "/v1/enroll";
const CONFIRM_PATH: &str = "/v1/confirm";
const LOOKUP_PATH: &str = "/v1/lookup";
const UPDATE_PATH: &str = "/v1/update";
const UNENROLL_PATH: &str = "/v1/unenroll";

pub struct PushClient {
	endpoint: Endpoint,
	trust: Trust,
	clock: fn() -> i64,
	limits: Limits,
	connection: Mutex<Option<Connection>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered<T> {
	pub outcome: Result<T, PushError>,
	pub keys: Option<ServerKeys>,
}

impl PushClient {
	pub fn new(config: &ServerConfig<'_>) -> Result<PushClient, ConfigError> {
		let client = PushClient::on_any_origin(config)?;
		match client.trust {
			Trust::Official(_) if !client.endpoint.is_official() => {
				Err(ConfigError::OfficialUrl)
			}
			_ => Ok(client),
		}
	}

	fn on_any_origin(
		config: &ServerConfig<'_>,
	) -> Result<PushClient, ConfigError> {
		Ok(PushClient {
			endpoint: Endpoint::parse(config.url).ok_or(ConfigError::Url)?,
			trust: Trust::parse(&config.anchors)?,
			clock: unix_now,
			limits: Limits::DEFAULT,
			connection: Mutex::new(None),
		})
	}

	pub async fn keys(&self) -> Result<ServerKeys, PushError> {
		self.verified(async |_, keys| Ok(keys)).await
	}

	pub async fn enroll(
		&self,
		subscription: &Subscription,
	) -> Result<(), PushError> {
		succeeded(
			self.post(ENROLL_PATH, wire::enroll_body(subscription))
				.await?,
		)
	}

	pub async fn confirm(
		&self,
		confirm: Confirm<'_>,
	) -> Result<Confirmation, PushError> {
		let reply = self
			.post(CONFIRM_PATH, wire::confirm_body(&confirm))
			.await?;
		match reply.status {
			StatusCode::ACCEPTED => Ok(Confirmation::Registering),
			status if status.is_success() => {
				Ok(Confirmation::Token(wire::fcm_token(&reply.body)?))
			}
			_ => Err(failure(reply)),
		}
	}

	pub async fn lookup(&self, lookup: Lookup<'_>) -> Answered<Registration> {
		self.answered(LOOKUP_PATH, wire::lookup_body(&lookup), registered)
			.await
	}

	pub async fn update(&self, update: Update<'_>) -> Answered<()> {
		self.answered(UPDATE_PATH, wire::update_body(&update), succeeded)
			.await
	}

	pub async fn unenroll(&self, record: &Record) -> Result<(), PushError> {
		succeeded(self.post(UNENROLL_PATH, wire::record_body(record)).await?)
	}

	async fn post(
		&self,
		path: &str,
		body: Vec<u8>,
	) -> Result<Reply, PushError> {
		self.verified(async move |connection, _| {
			Ok(connection.post(path, body).await?)
		})
		.await
	}

	async fn answered<T>(
		&self,
		path: &str,
		body: Vec<u8>,
		read: fn(Reply) -> Result<T, PushError>,
	) -> Answered<T> {
		let mut answering = None;
		let reply = self
			.verified(async |connection, keys| {
				answering = match self.trust {
					Trust::Official(_) => Some(keys),
					Trust::Custom(_) => None,
				};
				Ok(connection.post(path, body).await?)
			})
			.await;
		Answered {
			outcome: reply.and_then(read),
			keys: answering,
		}
	}

	async fn verified<T>(
		&self,
		then: impl AsyncFnOnce(&mut Connection, ServerKeys) -> Result<T, PushError>,
	) -> Result<T, PushError> {
		let mut slot = self.connection.lock().await;
		let mut connection = self.open(slot.take()).await?;
		let mut checked = self.verify(&mut connection).await;
		if checked == Err(VerificationFailure::KeysBinding.into()) {
			connection = self.connect().await?;
			checked = self.verify(&mut connection).await;
		}
		let outcome = match checked {
			Ok(keys) => then(&mut connection, keys).await,
			Err(error) => Err(error),
		};
		if !matches!(
			outcome,
			Err(PushError::Transient(_) | PushError::Verification(_))
		) {
			*slot = Some(connection);
		}
		outcome
	}

	async fn open(
		&self,
		previous: Option<Connection>,
	) -> Result<Connection, Transient> {
		if let Some(mut previous) = previous {
			if previous.reusable((self.clock)()).await {
				return Ok(previous);
			}
		}
		self.connect().await
	}

	async fn connect(&self) -> Result<Connection, Transient> {
		match &self.trust {
			Trust::Official(_) => {
				transport::connect_attested(
					&self.endpoint,
					(self.clock)(),
					self.limits,
				)
				.await
			}
			Trust::Custom(custom) => {
				transport::connect_web_pki(
					&self.endpoint,
					&custom.roots,
					self.limits,
				)
				.await
			}
		}
	}

	async fn verify(
		&self,
		connection: &mut Connection,
	) -> Result<ServerKeys, PushError> {
		match &self.trust {
			Trust::Official(official) => {
				self.attest(official, connection).await
			}
			Trust::Custom(custom) => {
				let keys = fetch_keys(connection).await?;
				if keys == custom.keys {
					Ok(keys)
				} else {
					Err(VerificationFailure::KeysMismatch.into())
				}
			}
		}
	}

	async fn attest(
		&self,
		official: &Official,
		connection: &mut Connection,
	) -> Result<ServerKeys, PushError> {
		let token = fetch(connection, ATTESTATION_PATH)
			.await
			.map_err(Transient::without_retry_after)?;
		let gated = Gate {
			root_sha256: &official.root_sha256,
			audience: &self.endpoint.origin,
			project_id: &official.project_id,
			tls_nonce: &attestation::tls_nonce(connection.spki_sha256()),
			tokens_from: official.tokens_from,
			now: (self.clock)(),
		}
		.admit(&token)?;
		let attested = gated.attested()?;
		if !official.approved_digests.contains(&attested.image_digest) {
			return Err(VerificationFailure::DigestNotAllowed.into());
		}
		let keys = fetch_keys(connection).await?;
		if attested.keys_nonce != attestation::keys_nonce(&keys) {
			return Err(VerificationFailure::KeysBinding.into());
		}
		if alarmed(&fetch(connection, STATUS_PATH).await?)? {
			return Err(VerificationFailure::Alarm.into());
		}
		Ok(keys)
	}
}

#[cfg(test)]
impl PushClient {
	pub(crate) fn unbound(
		config: &ServerConfig<'_>,
	) -> Result<PushClient, ConfigError> {
		PushClient::on_any_origin(config)
	}

	pub(crate) fn dialing(mut self, address: SocketAddr) -> Self {
		assert!(address.ip().is_loopback(), "only loopback is dialed");
		self.endpoint.dialed = Some(address);
		self
	}

	pub(crate) fn within(mut self, limits: Limits) -> Self {
		self.limits = limits;
		self
	}

	pub(crate) fn trusting(mut self, roots: Vec<X509>) -> Self {
		if let Trust::Custom(custom) = &mut self.trust {
			custom.roots = roots;
		}
		self
	}

	pub(crate) fn at(mut self, clock: fn() -> i64) -> Self {
		self.clock = clock;
		self
	}
}

fn unix_now() -> i64 {
	SystemTime::now()
		.duration_since(UNIX_EPOCH)
		.map_or(0, |elapsed| elapsed.as_secs() as i64)
}

async fn fetch(
	connection: &mut Connection,
	path: &str,
) -> Result<Bytes, Transient> {
	let reply = connection.get(path).await?;
	if reply.status.is_success() {
		Ok(reply.body)
	} else {
		Err(transient(reply.status, reply.retry_after))
	}
}

async fn fetch_keys(
	connection: &mut Connection,
) -> Result<ServerKeys, Transient> {
	ServerKeys::parse(&fetch(connection, KEYS_PATH).await?)
		.ok_or(Transient::MalformedResponse)
}

fn alarmed(status: &[u8]) -> Result<bool, Transient> {
	match serde_json::from_slice::<Value>(status) {
		Ok(Value::Object(status)) => Ok(!matches!(
			status.get("alarm"),
			None | Some(Value::Null | Value::Bool(false))
		)),
		_ => Err(Transient::MalformedResponse),
	}
}

fn failure(reply: Reply) -> PushError {
	classify(reply.status, &reply.body, reply.retry_after)
}

fn registered(reply: Reply) -> Result<Registration, PushError> {
	if reply.status.is_success() {
		Ok(wire::registration(&reply.body)?)
	} else {
		Err(failure(reply))
	}
}

fn succeeded(reply: Reply) -> Result<(), PushError> {
	if reply.status.is_success() {
		Ok(())
	} else {
		Err(failure(reply))
	}
}

#[cfg(test)]
mod tests;
