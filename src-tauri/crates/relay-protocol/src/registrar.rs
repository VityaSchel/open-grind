use std::collections::BTreeSet;
use std::future::Future;

use crate::countdown::Countdown;
use crate::lane::{GrindrLane, GRINDR_LANE};
use crate::ledger::{
	Ledger, Registration, RelayBreak, RelayTarget, Store, Unwritten,
};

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

pub struct Registrar<'a, S, R, K> {
	ledger: &'a Ledger<S>,
	registry: &'a R,
	settling: &'a K,
	lane: &'a GrindrLane,
}

enum Deletion<'a, C> {
	Unbounded,
	Within(Countdown<'a, C>),
}

struct Landing<'a, S: Store> {
	ledger: &'a Ledger<S>,
	token: &'a str,
	answered: bool,
}

impl<S: Store> Drop for Landing<'_, S> {
	fn drop(&mut self) {
		let landed = if self.answered {
			self.ledger.registration_answered(self.token)
		} else {
			self.ledger.registration_cancelled(self.token)
		};
		landed.ok();
	}
}

impl<'a, S: Store, R: TokenRegistry, K: Settling> Registrar<'a, S, R, K> {
	pub fn new(
		ledger: &'a Ledger<S>,
		registry: &'a R,
		settling: &'a K,
	) -> Registrar<'a, S, R, K> {
		Registrar {
			ledger,
			registry,
			settling,
			lane: &GRINDR_LANE,
		}
	}

	#[cfg(test)]
	pub(crate) fn in_lane(
		ledger: &'a Ledger<S>,
		registry: &'a R,
		settling: &'a K,
		lane: &'a GrindrLane,
	) -> Registrar<'a, S, R, K> {
		Registrar {
			ledger,
			registry,
			settling,
			lane,
		}
	}

	pub async fn register(&self) -> RelayOutcome {
		if !self.settling.settled() {
			return RelayOutcome::Failed;
		}
		let _lane = self.lane.enter().await;
		self.registering().await
	}

	async fn registering(&self) -> RelayOutcome {
		let ledger = self.ledger;
		self.orphans_deleted().await;
		let (instance, profile_id, token) = match ledger.registration() {
			Registration::Skip(outcome) => return outcome,
			Registration::Paused {
				instance,
				profile_id,
				tokens,
			} => return self.delete_each(&instance, &profile_id, tokens).await,
			Registration::Due {
				instance,
				profile_id,
				token,
			} => (instance, profile_id, token),
		};
		if ledger.registration_starting(&token).is_err() {
			return RelayOutcome::Failed;
		}
		let mut landing = Landing {
			ledger,
			token: &token,
			answered: false,
		};
		let answer = self.registry.register(&token, &profile_id).await;
		landing.answered = true;
		drop(landing);
		match answer {
			RelayAnswer::Accepted => {
				if ledger.record_registered_of(&token, &profile_id).is_err() {
					return RelayOutcome::Failed;
				}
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

	pub async fn adopt(
		&self,
		target: &RelayTarget,
		token: &str,
	) -> RelayOutcome {
		if !self.settling.settled() {
			return RelayOutcome::Failed;
		}
		let _lane = self.lane.enter().await;
		match self.ledger.adopt_token(target, token) {
			Ok(true) => self.registering().await,
			Ok(false) => RelayOutcome::Done,
			Err(Unwritten) => RelayOutcome::Failed,
		}
	}

	pub async fn unregister_all(&self) -> RelayOutcome {
		let _lane = self.lane.enter().await;
		let orphan_deletion = self.orphans_deleted().await;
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
		let _lane = self.lane.enter().await;
		let orphan_deletion = match self
			.ledger
			.orphans()
			.filter(|orphans| orphans.profile_id == profile_id)
		{
			Some(orphans) => {
				self.delete_orphans_by::<fn() -> i64>(
					profile_id,
					orphans.tokens,
					Deletion::Unbounded,
				)
				.await
			}
			None => RelayOutcome::Done,
		};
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
		let _lane = self.lane.enter().await;
		self.orphans_deleted().await
	}

	pub async fn delete_orphans_promptly<C: Fn() -> i64>(
		&self,
		now_ms: &C,
	) -> RelayOutcome {
		let _lane = self.lane.enter().await;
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

	async fn orphans_deleted(&self) -> RelayOutcome {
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
			if self.ledger.landing(token) {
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

	async fn delete_each(
		&self,
		instance: &str,
		profile_id: &str,
		tokens: BTreeSet<String>,
	) -> RelayOutcome {
		let mut undeleted = false;
		for token in &tokens {
			if self.ledger.landing(token) {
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
