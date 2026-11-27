use std::collections::BTreeSet;
use std::future::Future;

use crate::countdown::Countdown;
use crate::ledger::{Ledger, RelayBreak, Store, Unwritten};

pub const PROMPT_LIMIT_MS: i64 = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayAnswer {
	Accepted,
	Retryable,
	AccountChanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayOutcome {
	Done,
	Failed,
	AccountChanged,
	Unpaired,
}

pub trait TokenRegistry {
	fn register(
		&self,
		token: &str,
		profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send;

	fn unregister(
		&self,
		token: &str,
		profile_id: &str,
	) -> impl Future<Output = RelayAnswer> + Send;

	fn unregister_within(
		&self,
		token: &str,
		profile_id: &str,
		limit_ms: i64,
	) -> impl Future<Output = Option<RelayAnswer>> + Send;
}

pub trait Settling {
	fn settled(&self) -> bool;
}

pub struct AlwaysSettled;

impl Settling for AlwaysSettled {
	fn settled(&self) -> bool {
		true
	}
}

pub struct Registrar<'a, S, R, K = AlwaysSettled> {
	ledger: &'a Ledger<S>,
	registry: &'a R,
	settling: &'a K,
}

enum Deletion<'a, C> {
	Unbounded,
	Within(Countdown<'a, C>),
}

impl<'a, S: Store, R: TokenRegistry> Registrar<'a, S, R> {
	pub fn new(ledger: &'a Ledger<S>, registry: &'a R) -> Registrar<'a, S, R> {
		Registrar {
			ledger,
			registry,
			settling: &AlwaysSettled,
		}
	}
}

impl<'a, S, R, K> Registrar<'a, S, R, K> {
	pub fn settled_by<L: Settling>(
		self,
		settling: &'a L,
	) -> Registrar<'a, S, R, L> {
		Registrar {
			ledger: self.ledger,
			registry: self.registry,
			settling,
		}
	}
}

impl<S: Store, R: TokenRegistry, K: Settling> Registrar<'_, S, R, K> {
	pub async fn register(&self) -> RelayOutcome {
		let ledger = self.ledger;
		if ledger.retiring() {
			return RelayOutcome::Done;
		}
		if !self.settling.settled() {
			return RelayOutcome::Failed;
		}
		self.delete_orphans().await;
		let Some(instance) = ledger.instance() else {
			return RelayOutcome::Unpaired;
		};
		if !ledger.paired() || ledger.broken().is_some() {
			return RelayOutcome::Unpaired;
		}
		let Some(profile_id) = ledger.profile_id() else {
			return RelayOutcome::Unpaired;
		};
		let Some(token) = ledger.fcm_token() else {
			return RelayOutcome::Done;
		};
		let _flight = ledger.take_flight(&token);
		if ledger.registration_starting(&token).is_err() {
			return RelayOutcome::Failed;
		}
		match self.registry.register(&token, &profile_id).await {
			RelayAnswer::Accepted => {
				if ledger.record_registered_of(&token, &profile_id).is_err() {
					return RelayOutcome::Failed;
				}
				self.delete_landed_orphan(&token, &profile_id).await;
				let retired = self
					.delete_each(
						&instance,
						&profile_id,
						ledger.pending_delete_of(&profile_id),
					)
					.await;
				if retired == RelayOutcome::AccountChanged {
					retired
				} else {
					RelayOutcome::Done
				}
			}
			RelayAnswer::AccountChanged => {
				self.account_changed(&instance, &profile_id)
			}
			RelayAnswer::Retryable => RelayOutcome::Failed,
		}
	}

	pub async fn unregister_all(&self) -> RelayOutcome {
		let orphan_deletion = self.delete_orphans().await;
		let (Some(instance), Some(profile_id)) =
			(self.ledger.instance(), self.ledger.profile_id())
		else {
			return orphan_deletion;
		};
		let paired_deletion = self
			.delete_each(&instance, &profile_id, self.ledger.every_token())
			.await;
		if paired_deletion == RelayOutcome::Done {
			orphan_deletion
		} else {
			paired_deletion
		}
	}

	pub async fn tear_down(&self, profile_id: &str) -> RelayOutcome {
		let orphan_deletion = self.delete_orphans_of(profile_id).await;
		let Some(instance) = self.ledger.instance() else {
			return orphan_deletion;
		};
		if self.ledger.profile_id().as_deref() != Some(profile_id) {
			return orphan_deletion;
		}
		let paired_deletion = self
			.delete_each(&instance, profile_id, self.ledger.every_token())
			.await;
		if paired_deletion == RelayOutcome::Done {
			orphan_deletion
		} else {
			paired_deletion
		}
	}

	pub async fn delete_orphans(&self) -> RelayOutcome {
		let Some(orphans) = self.ledger.orphans() else {
			return RelayOutcome::Done;
		};
		self.delete_orphans_by::<fn() -> i64>(
			&orphans.profile_id,
			orphans.tokens,
			Deletion::Unbounded,
		)
		.await
	}

	pub async fn delete_orphans_promptly<C: Fn() -> i64>(
		&self,
		now_ms: &C,
	) -> RelayOutcome {
		let countdown = Countdown::new(PROMPT_LIMIT_MS, now_ms);
		let Some(orphans) = self.ledger.orphans() else {
			return RelayOutcome::Done;
		};
		self.delete_orphans_by(
			&orphans.profile_id,
			orphans.tokens,
			Deletion::Within(countdown),
		)
		.await
	}

	async fn delete_orphans_of(&self, profile_id: &str) -> RelayOutcome {
		let Some(orphans) = self
			.ledger
			.orphans()
			.filter(|orphans| orphans.profile_id == profile_id)
		else {
			return RelayOutcome::Done;
		};
		self.delete_orphans_by::<fn() -> i64>(
			profile_id,
			orphans.tokens,
			Deletion::Unbounded,
		)
		.await
	}

	async fn delete_orphans_by<C: Fn() -> i64>(
		&self,
		profile_id: &str,
		tokens: BTreeSet<String>,
		deletion: Deletion<'_, C>,
	) -> RelayOutcome {
		let mut undeleted = false;
		for token in &tokens {
			if !self.ledger.orphaned(token, profile_id) {
				continue;
			}
			if self.ledger.in_flight(token) {
				undeleted = true;
				continue;
			}
			let answer = match &deletion {
				Deletion::Unbounded => {
					self.registry.unregister(token, profile_id).await
				}
				Deletion::Within(countdown) => {
					let left_ms = countdown.left_ms();
					if left_ms == 0 {
						return RelayOutcome::Failed;
					}
					self.registry
						.unregister_within(token, profile_id, left_ms)
						.await
						.unwrap_or(RelayAnswer::Retryable)
				}
			};
			match answer {
				RelayAnswer::Accepted => {
					if self.ledger.orphan_deleted_of(token, profile_id).is_err()
					{
						undeleted = true;
					}
				}
				RelayAnswer::AccountChanged => {
					return match self.ledger.drop_orphans(Some(profile_id)) {
						Ok(()) => RelayOutcome::Done,
						Err(Unwritten) => RelayOutcome::Failed,
					};
				}
				RelayAnswer::Retryable => undeleted = true,
			}
		}
		if undeleted {
			RelayOutcome::Failed
		} else {
			RelayOutcome::Done
		}
	}

	async fn delete_landed_orphan(&self, token: &str, profile_id: &str) {
		if !self.ledger.orphaned(token, profile_id) {
			return;
		}
		let recorded = match self.registry.unregister(token, profile_id).await {
			RelayAnswer::Accepted => {
				self.ledger.orphan_deleted_of(token, profile_id)
			}
			RelayAnswer::AccountChanged => {
				self.ledger.drop_orphans(Some(profile_id))
			}
			RelayAnswer::Retryable => Ok(()),
		};
		recorded.ok();
	}

	async fn delete_each(
		&self,
		instance: &str,
		profile_id: &str,
		tokens: BTreeSet<String>,
	) -> RelayOutcome {
		let mut undeleted = false;
		for token in &tokens {
			if self.ledger.in_flight(token) {
				undeleted = true;
				continue;
			}
			match self.registry.unregister(token, profile_id).await {
				RelayAnswer::Accepted => {
					if self.ledger.record_deleted_of(token, profile_id).is_err()
					{
						undeleted = true;
					}
				}
				RelayAnswer::AccountChanged => {
					return self.account_changed(instance, profile_id)
				}
				RelayAnswer::Retryable => undeleted = true,
			}
		}
		if undeleted {
			RelayOutcome::Failed
		} else {
			RelayOutcome::Done
		}
	}

	fn account_changed(
		&self,
		instance: &str,
		profile_id: &str,
	) -> RelayOutcome {
		match self.ledger.mark_broken_of(
			RelayBreak::AccountChanged,
			instance,
			profile_id,
		) {
			Ok(()) => RelayOutcome::AccountChanged,
			Err(Unwritten) => RelayOutcome::Failed,
		}
	}
}

#[cfg(test)]
mod tests;
