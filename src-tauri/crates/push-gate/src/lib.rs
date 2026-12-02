use std::future::Future;

use push_client::{
	Answered, Confirm, Confirmation, Lookup, PushClient, PushError, Record,
	Registration, ServerKeys, Subscription, Update,
};
use relay_protocol::{
	Admission, KillSwitch, RelayKey, ServerCall, Shutdown, StopGate, Store,
};

pub trait PushServer {
	fn keys(
		&self,
	) -> impl Future<Output = Result<ServerKeys, PushError>> + Send;

	fn enroll(
		&self,
		subscription: &Subscription,
	) -> impl Future<Output = Result<(), PushError>> + Send;

	fn confirm(
		&self,
		confirm: Confirm<'_>,
	) -> impl Future<Output = Result<Confirmation, PushError>> + Send;

	fn lookup(
		&self,
		record: &Record,
	) -> impl Future<Output = Result<Registration, PushError>> + Send;

	fn lookup_answered(
		&self,
		record: &Record,
	) -> impl Future<Output = Answered<Registration>> + Send;

	fn update(
		&self,
		update: Update<'_>,
	) -> impl Future<Output = Result<(), PushError>> + Send;

	fn unenroll(
		&self,
		record: &Record,
	) -> impl Future<Output = Result<(), PushError>> + Send;
}

impl PushServer for PushClient {
	fn keys(
		&self,
	) -> impl Future<Output = Result<ServerKeys, PushError>> + Send {
		PushClient::keys(self)
	}

	fn enroll(
		&self,
		subscription: &Subscription,
	) -> impl Future<Output = Result<(), PushError>> + Send {
		PushClient::enroll(self, subscription)
	}

	fn confirm(
		&self,
		confirm: Confirm<'_>,
	) -> impl Future<Output = Result<Confirmation, PushError>> + Send {
		PushClient::confirm(self, confirm)
	}

	async fn lookup(&self, record: &Record) -> Result<Registration, PushError> {
		PushClient::lookup(self, Lookup { record, app: None })
			.await
			.outcome
	}

	fn lookup_answered(
		&self,
		record: &Record,
	) -> impl Future<Output = Answered<Registration>> + Send {
		PushClient::lookup(self, Lookup { record, app: None })
	}

	async fn update(&self, update: Update<'_>) -> Result<(), PushError> {
		PushClient::update(self, update).await.outcome
	}

	fn unenroll(
		&self,
		record: &Record,
	) -> impl Future<Output = Result<(), PushError>> + Send {
		PushClient::unenroll(self, record)
	}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gated {
	Refused,
	Failed(PushError),
}

pub struct GatedServer<'a, P, S, D> {
	server: &'a P,
	kill_switch: &'a KillSwitch<'a, S, D>,
}

impl<'a, P: PushServer, S: Store, D: Shutdown> GatedServer<'a, P, S, D> {
	pub fn new(
		server: &'a P,
		kill_switch: &'a KillSwitch<'a, S, D>,
	) -> GatedServer<'a, P, S, D> {
		GatedServer {
			server,
			kill_switch,
		}
	}

	pub async fn keys(&self) -> Result<ServerKeys, Gated> {
		self.admit(ServerCall::Keys)?;
		self.server.keys().await.map_err(Gated::Failed)
	}

	pub async fn check(&self, pinned: &RelayKey) -> Result<bool, Gated> {
		self.admit(ServerCall::Check)?;
		let keys = self.server.keys().await.map_err(Gated::Failed)?;
		Ok(keys.relay_key == *pinned)
	}

	pub async fn enroll(
		&self,
		subscription: &Subscription,
	) -> Result<(), Gated> {
		self.admit(ServerCall::Enroll)?;
		self.server
			.enroll(subscription)
			.await
			.map_err(Gated::Failed)
	}

	pub async fn confirm(
		&self,
		confirm: Confirm<'_>,
	) -> Result<Confirmation, Gated> {
		self.admit(ServerCall::Confirm)?;
		self.server.confirm(confirm).await.map_err(Gated::Failed)
	}

	pub async fn lookup(&self, record: &Record) -> Result<Registration, Gated> {
		self.admit(ServerCall::Lookup)?;
		self.server.lookup(record).await.map_err(Gated::Failed)
	}

	pub async fn lookup_answered(
		&self,
		record: &Record,
	) -> Result<Answered<Registration>, Gated> {
		self.admit(ServerCall::Lookup)?;
		Ok(self.server.lookup_answered(record).await)
	}

	pub async fn update(&self, update: Update<'_>) -> Result<(), Gated> {
		self.admit(ServerCall::Update)?;
		self.server.update(update).await.map_err(Gated::Failed)
	}

	pub async fn unenroll(&self, record: &Record) -> Result<(), Gated> {
		self.admit(ServerCall::Unenroll)?;
		self.server.unenroll(record).await.map_err(Gated::Failed)
	}

	fn admit(&self, call: ServerCall) -> Result<(), Gated> {
		match StopGate::new(self.kill_switch).admit(call) {
			Admission::Open(_) => Ok(()),
			Admission::Refused(_) => Err(Gated::Refused),
		}
	}
}

#[cfg(test)]
mod tests;
