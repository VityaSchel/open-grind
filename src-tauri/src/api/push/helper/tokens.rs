use std::future::Future;
use std::time::Duration;

use grindr::Method;
use relay_protocol::{RelayAnswer, TokenRegistry};
use serde::Serialize;
use tokio::sync::oneshot;

const REGISTER_PATH: &str = "/v3/gcm-push-tokens";
const UNREGISTER_PATH: &str = "/v3/push-tokens/";

pub(in crate::api::push) trait Spawner:
	Clone + Send + Sync + 'static
{
	fn spawn(&self, task: impl Future<Output = ()> + Send + 'static);
}

pub(in crate::api::push) fn detached<T: Send + 'static>(
	spawner: &impl Spawner,
	task: impl Future<Output = T> + Send + 'static,
) -> oneshot::Receiver<T> {
	let (sender, receiver) = oneshot::channel();
	spawner.spawn(async move {
		sender.send(task.await).ok();
	});
	receiver
}

pub(in crate::api::push) async fn within<T>(
	limit: Duration,
	answer: oneshot::Receiver<T>,
) -> Option<T> {
	tokio::time::timeout(limit, answer).await.ok()?.ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::api::push) enum Account {
	Paired,
	Changed,
	SignedOut,
	Unknown,
}

pub(in crate::api::push) trait GrindrCalls:
	Clone + Send + Sync + 'static
{
	fn account(&self, profile_id: &str) -> Account;

	fn send(
		&self,
		request: TokenRequest,
	) -> impl Future<Output = Option<u16>> + Send;

	fn left(&self, profile_id: &str) -> impl Future<Output = ()> + Send;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::api::push) enum TokenCall {
	Register,
	Unregister,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::api::push) struct TokenRequest {
	pub(in crate::api::push) method: Method,
	pub(in crate::api::push) path: String,
	pub(in crate::api::push) body: Option<Registration>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::api::push) struct Registration {
	vendor_provided_identifier: String,
	token: String,
}

impl Registration {
	fn of(token: &str) -> Option<Registration> {
		let printable = token.bytes().all(|byte| (0x21..=0x7E).contains(&byte));
		let (identifier, rest) = token.split_once(':')?;
		(printable && !identifier.is_empty() && !rest.is_empty()).then(|| {
			Registration {
				vendor_provided_identifier: identifier.to_owned(),
				token: token.to_owned(),
			}
		})
	}
}

impl TokenCall {
	pub(in crate::api::push) fn request(
		self,
		token: &str,
	) -> Option<TokenRequest> {
		match self {
			TokenCall::Register => {
				Registration::of(token).map(|registration| TokenRequest {
					method: Method::POST,
					path: REGISTER_PATH.to_owned(),
					body: Some(registration),
				})
			}
			TokenCall::Unregister => Some(TokenRequest {
				method: Method::DELETE,
				path: unregister_path(token),
				body: None,
			}),
		}
	}

	pub(in crate::api::push) fn answer(self, status: u16) -> RelayAnswer {
		let succeeded = (200..300).contains(&status);
		let accepted = match self {
			TokenCall::Register => succeeded,
			TokenCall::Unregister => succeeded || status == 404,
		};
		if accepted {
			RelayAnswer::Accepted
		} else {
			RelayAnswer::Retryable
		}
	}
}

fn unregister_path(token: &str) -> String {
	let encoded: String = token
		.bytes()
		.map(|byte| match byte {
			b'A'..=b'Z'
			| b'a'..=b'z'
			| b'0'..=b'9'
			| b'-'
			| b'_'
			| b'.'
			| b'!'
			| b'~'
			| b'*'
			| b'\''
			| b'('
			| b')' => char::from(byte).to_string(),
			_ => format!("%{byte:02X}"),
		})
		.collect();
	format!("{UNREGISTER_PATH}{encoded}")
}

pub(in crate::api::push) struct Answering<C, P> {
	pub(in crate::api::push) calls: C,
	pub(in crate::api::push) spawner: P,
}

impl<C: GrindrCalls, P: Spawner> Answering<C, P> {
	pub(in crate::api::push) async fn answered(
		self,
		call: TokenCall,
		token: String,
		profile_id: String,
	) -> RelayAnswer {
		let Answering { calls, spawner } = self;
		match calls.account(&profile_id) {
			Account::Paired => {}
			Account::Changed | Account::SignedOut => {
				return RelayAnswer::AccountChanged;
			}
			Account::Unknown => return RelayAnswer::Retryable,
		}
		let Some(request) = call.request(&token) else {
			return RelayAnswer::Retryable;
		};
		let status = match call {
			TokenCall::Register => {
				let status = calls.send(request).await;
				return registered(&calls, &token, &profile_id, status).await;
			}
			TokenCall::Unregister => {
				let sending = calls.clone();
				let answer =
					detached(
						&spawner,
						async move { sending.send(request).await },
					);
				tokio::select! {
					biased;
					() = calls.left(&profile_id) => {
						return RelayAnswer::AccountChanged;
					}
					status = answer => status.ok().flatten(),
				}
			}
		};
		status.map_or(RelayAnswer::Retryable, |status| call.answer(status))
	}
}

async fn registered<C: GrindrCalls>(
	calls: &C,
	token: &str,
	profile_id: &str,
	status: Option<u16>,
) -> RelayAnswer {
	let answer = status.map_or(RelayAnswer::Retryable, |status| {
		TokenCall::Register.answer(status)
	});
	if answer != RelayAnswer::Accepted {
		return answer;
	}
	match calls.account(profile_id) {
		Account::Paired | Account::Unknown => RelayAnswer::Accepted,
		Account::SignedOut => RelayAnswer::AccountChanged,
		Account::Changed => {
			if let Some(withdrawal) = TokenCall::Unregister.request(token) {
				calls.send(withdrawal).await;
			}
			RelayAnswer::AccountChanged
		}
	}
}

pub(in crate::api::push) struct GrindrRegistry<C, P> {
	pub(in crate::api::push) calls: C,
	pub(in crate::api::push) spawner: P,
}

impl<C: GrindrCalls, P: Spawner> GrindrRegistry<C, P> {
	fn answering(&self) -> Answering<C, P> {
		Answering {
			calls: self.calls.clone(),
			spawner: self.spawner.clone(),
		}
	}
}

impl<C: GrindrCalls, P: Spawner> TokenRegistry for GrindrRegistry<C, P> {
	fn register(
		&self,
		token: &str,
		profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send {
		self.answering().answered(
			TokenCall::Register,
			token.to_owned(),
			profile_id.to_owned(),
		)
	}

	fn unregister(
		&self,
		token: &str,
		profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send {
		self.answering().answered(
			TokenCall::Unregister,
			token.to_owned(),
			profile_id.to_owned(),
		)
	}

	fn unregister_within(
		&self,
		token: &str,
		profile_id: &str,
		limit_ms: i64,
	) -> impl Future<Output = Option<RelayAnswer>> + Send {
		let answer = detached(
			&self.spawner,
			self.answering().answered(
				TokenCall::Unregister,
				token.to_owned(),
				profile_id.to_owned(),
			),
		);
		let limit = Duration::from_millis(u64::try_from(limit_ms).unwrap_or(0));
		within(limit, answer)
	}
}

#[cfg(test)]
mod tests;
