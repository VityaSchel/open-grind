use std::time::{SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use http::StatusCode;
use serde_json::Value;
use tokio::sync::Mutex;

use crate::allow_list::AllowList;
use crate::attestation::{self, Expectations};
use crate::config::{ConfigError, Endpoint, Official, ServerConfig, Trust};
use crate::error::{
	classify, transient, PushError, Transient, VerificationFailure,
};
use crate::keys::ServerKeys;
use crate::transport::{self, Connection, Reply, ServerCertificate};
use crate::wire::{
	self, Confirm, Confirmation, Record, Registration, Subscription, Update,
};

const ATTESTATION_PATH: &str = "/v1/attestation";
const ALLOW_LIST_PATH: &str = "/v1/allowlist";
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
	certificate: ServerCertificate,
	connection: Mutex<Option<Connection>>,
}

impl PushClient {
	pub fn new(config: &ServerConfig<'_>) -> Result<PushClient, ConfigError> {
		let endpoint = Endpoint::parse(config.url).ok_or(ConfigError::Url)?;
		let trust = Trust::parse(&config.anchors)?;
		let certificate = match trust {
			Trust::Official(_) => ServerCertificate::Attested,
			Trust::Custom(_) => {
				ServerCertificate::Roots(transport::web_pki_roots())
			}
		};
		Ok(PushClient {
			endpoint,
			trust,
			certificate,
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

	pub async fn lookup(
		&self,
		record: &Record,
	) -> Result<Registration, PushError> {
		let reply = self.post(LOOKUP_PATH, wire::record_body(record)).await?;
		if reply.status.is_success() {
			Ok(wire::registration(&reply.body)?)
		} else {
			Err(failure(reply))
		}
	}

	pub async fn update(&self, update: Update<'_>) -> Result<(), PushError> {
		succeeded(self.post(UPDATE_PATH, wire::update_body(&update)).await?)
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

	async fn verified<T>(
		&self,
		then: impl AsyncFnOnce(&mut Connection, ServerKeys) -> Result<T, PushError>,
	) -> Result<T, PushError> {
		let mut slot = self.connection.lock().await;
		let mut connection = self.open(slot.take()).await?;
		let outcome = match self.verify(&mut connection).await {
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
			if previous.reusable().await {
				return Ok(previous);
			}
		}
		transport::connect(&self.endpoint, &self.certificate).await
	}

	async fn verify(
		&self,
		connection: &mut Connection,
	) -> Result<ServerKeys, PushError> {
		match &self.trust {
			Trust::Official(official) => {
				self.attest(official, connection).await
			}
			Trust::Custom(expected) => {
				let keys = fetch_keys(connection).await?;
				if keys == *expected {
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
		let token = fetch(connection, ATTESTATION_PATH).await?;
		let token = std::str::from_utf8(&token)
			.map_err(|_| Transient::MalformedResponse)?;
		let attested = attestation::verify(
			token,
			&Expectations {
				root_sha256: &official.root_sha256,
				audience: &self.endpoint.origin,
				project_id: &official.project_id,
				now: unix_now(),
			},
		)?;
		if attested.tls_nonce
			!= attestation::tls_nonce(connection.spki_sha256())
		{
			return Err(VerificationFailure::TlsBinding.into());
		}
		if !official.allows(&attested.image_digest) {
			let signed = fetch(connection, ALLOW_LIST_PATH).await?;
			official.adopt(AllowList::verify_signed(
				&signed,
				&official.release_key,
			)?);
			if !official.allows(&attested.image_digest) {
				return Err(VerificationFailure::DigestNotAllowed.into());
			}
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
	pub(crate) fn trusting(mut self, roots: Vec<boring2::x509::X509>) -> Self {
		self.certificate = ServerCertificate::Roots(roots);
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

fn succeeded(reply: Reply) -> Result<(), PushError> {
	if reply.status.is_success() {
		Ok(())
	} else {
		Err(failure(reply))
	}
}

#[cfg(test)]
mod tests;
