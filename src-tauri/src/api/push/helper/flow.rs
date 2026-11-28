use std::time::Duration;

use push_client::{PushError, Record, Registration};
use push_gate::{Gated, GatedServer};
use push_helper_link::{Effect, HelperLedger, LookupAnswer, TokenChange};
use relay_protocol::{
	Enrollment, KillSwitch, Maintenance, RelayOutcome, RelayRecord, Shutdown,
	Stop, Store, UnenrollAnswer, PROMPT_LIMIT_MS, STOP_RETRY_SECONDS,
};
use tokio::sync::{oneshot, MutexGuard};

use super::relay::{
	registration_pending, schedule_refresh, Device, HelperKillSwitch,
	LoadFailure, Notice, Relay,
};
use super::rules::{
	helper_record, helper_server, lookup_answer, state_of, Availability,
};
use super::tokens::detached;
use super::HelperState;
use crate::api::push::PushError as AppPushError;
use crate::error::AppError;

pub(super) const TOKEN_WAIT: Duration =
	Duration::from_millis(PROMPT_LIMIT_MS.unsigned_abs());
pub(super) const TRIGGER_LOCK_WAIT: Duration = Duration::from_secs(5);
const STOP_KEY: &str = "stop";

type TokenWaits = Vec<oneshot::Receiver<RelayOutcome>>;

enum Reach<D: Device> {
	NotApplicable,
	Unavailable,
	Ready(&'static Relay<D>),
}

fn reach<D: Device>(device: &D) -> Reach<D> {
	if !device.applicable() {
		return Reach::NotApplicable;
	}
	match device.home().relay(device) {
		Some(relay) => Reach::Ready(relay),
		None => Reach::Unavailable,
	}
}

pub(super) async fn state<D: Device>(device: &D) -> HelperState {
	let _held = device.hold().await;
	let _flow = device.home().flow.lock().await;
	published(device).await
}

pub(super) async fn turn_on<D: Device>(
	device: &D,
) -> Result<HelperState, AppError> {
	let _held = device.hold().await;
	let waits = {
		let _flow = device.home().flow.lock().await;
		turning_on(device).await?
	};
	Ok(after_waiting(device, waits).await)
}

async fn turning_on<D: Device>(device: &D) -> Result<TokenWaits, AppError> {
	let mut waits = Vec::new();
	let Reach::Ready(relay) = reach(device) else {
		return Ok(waits);
	};
	if !device.helper_installed().await || !relay.kill_switch.settled() {
		return Ok(waits);
	}
	let server = helper_server(&device.push_server()).ok_or_else(failed)?;
	let profile_id = device.signed_in_profile().ok_or(AppError::NotSignedIn)?;
	let mut ledger = loaded(device, relay, &profile_id).ok_or_else(failed)?;
	device.mark_aborted_setup(None);
	let effects = ledger
		.turn_on(server, None, relay.kill_switch)
		.map_err(|_| failed())?;
	stored(device, &profile_id, &ledger)?;
	if !execute(device, relay, effects, &mut waits).await {
		ledger.cancel();
		stored(device, &profile_id, &ledger)?;
	}
	Ok(waits)
}

pub(super) async fn cancel<D: Device>(
	device: &D,
) -> Result<HelperState, AppError> {
	let _held = device.hold().await;
	let _flow = device.home().flow.lock().await;
	let Reach::Ready(relay) = reach(device) else {
		return Ok(published(device).await);
	};
	let profile_id = device.signed_in_profile().ok_or(AppError::NotSignedIn)?;
	let mut ledger = loaded(device, relay, &profile_id).ok_or_else(failed)?;
	ledger.cancel();
	stored(device, &profile_id, &ledger)?;
	Ok(published(device).await)
}

pub(super) async fn turn_off<D: Device>(
	device: &D,
) -> Result<HelperState, AppError> {
	let _held = device.hold().await;
	let waits = {
		let _flow = device.home().flow.lock().await;
		turning_off(device).await?
	};
	Ok(after_waiting(device, waits).await)
}

async fn turning_off<D: Device>(device: &D) -> Result<TokenWaits, AppError> {
	let mut waits = Vec::new();
	let Reach::Ready(relay) = reach(device) else {
		return Ok(waits);
	};
	let profile_id = device.signed_in_profile().ok_or(AppError::NotSignedIn)?;
	let mut ledger = loaded(device, relay, &profile_id).ok_or_else(failed)?;
	let effects = ledger.turn_off(relay.kill_switch).map_err(|_| failed())?;
	stored(device, &profile_id, &ledger)?;
	execute(device, relay, effects, &mut waits).await;
	Ok(waits)
}

pub(super) async fn receive<D: Device>(device: &D, url: &str) {
	let _held = device.hold().await;
	let waits = {
		let _flow = device.home().flow.lock().await;
		receiving(device, url).await
	};
	if let Some(waits) = waits {
		after_waiting(device, waits).await;
	}
}

async fn receiving<D: Device>(device: &D, url: &str) -> Option<TokenWaits> {
	let (Reach::Ready(relay), Some(profile_id)) =
		(reach(device), device.signed_in_profile())
	else {
		return None;
	};
	if !relay.kill_switch.settled() {
		return None;
	}
	let mut ledger = noticed(device, relay, &profile_id)?;
	let effects = ledger
		.receive(url, relay.kill_switch, &profile_id, device.now_seconds())
		.ok()?;
	if !device.store(&profile_id, &ledger) {
		return None;
	}
	let mut waits = Vec::new();
	execute(device, relay, effects, &mut waits).await;
	Some(waits)
}

pub(super) async fn launched<D: Device>(device: &D) {
	triggered(device).await;
}

pub(super) async fn foregrounded<D: Device>(device: &D) {
	triggered(device).await;
}

async fn triggered<D: Device>(device: &D) {
	let _held = device.hold().await;
	let waits = {
		let Some(_flow) = trigger_lock(device).await else {
			return;
		};
		match reach(device) {
			Reach::Ready(relay) => upkeep(device, relay).await,
			Reach::NotApplicable | Reach::Unavailable => Vec::new(),
		}
	};
	awaited(waits).await;
	let Some(_flow) = trigger_lock(device).await else {
		return;
	};
	if let Reach::Ready(relay) = reach(device) {
		schedule_refresh(device, relay.ledger, None);
	}
	published(device).await;
}

pub(super) async fn refreshed<D: Device>(device: &D) -> bool {
	let _held = device.hold().await;
	let finished = refreshing(device).await;
	match reach(device) {
		Reach::Ready(relay) => schedule_refresh(device, relay.ledger, None),
		Reach::Unavailable => device.submit_refresh(
			device.now_seconds().saturating_add(STOP_RETRY_SECONDS),
		),
		Reach::NotApplicable => {}
	}
	finished
}

async fn refreshing<D: Device>(device: &D) -> bool {
	let (relay, finished, waits) = {
		let Some(_flow) = trigger_lock(device).await else {
			return false;
		};
		let relay = match reach(device) {
			Reach::Ready(relay) => relay,
			Reach::NotApplicable => return true,
			Reach::Unavailable => return false,
		};
		let finished = finish_stops(device, relay);
		let mut waits = Vec::new();
		if registration_pending(relay.ledger) {
			waits.extend(token_change(relay, TokenChange::Register));
		} else if relay.ledger.orphans_pending() {
			waits.extend(token_change(relay, TokenChange::DeleteOrphans));
		}
		(relay, finished, waits)
	};
	awaited(waits).await;
	let Some(_flow) = trigger_lock(device).await else {
		return false;
	};
	published(device).await;
	finished
		&& !relay.ledger.orphans_pending()
		&& !registration_pending(relay.ledger)
}

async fn trigger_lock<D: Device>(
	device: &D,
) -> Option<MutexGuard<'static, ()>> {
	tokio::time::timeout(TRIGGER_LOCK_WAIT, device.home().flow.lock())
		.await
		.ok()
}

async fn after_waiting<D: Device>(
	device: &D,
	waits: TokenWaits,
) -> HelperState {
	awaited(waits).await;
	let _flow = device.home().flow.lock().await;
	if let Reach::Ready(relay) = reach(device) {
		schedule_refresh(device, relay.ledger, None);
	}
	published(device).await
}

async fn awaited(waits: TokenWaits) {
	let deadline = tokio::time::Instant::now() + TOKEN_WAIT;
	for answer in waits {
		tokio::time::timeout_at(deadline, answer).await.ok();
	}
}

async fn upkeep<D: Device>(device: &D, relay: &'static Relay<D>) -> TokenWaits {
	let mut waits = Vec::new();
	finish_stops(device, relay);
	if let Some(profile_id) = device.signed_in_profile() {
		look_up(device, relay, &profile_id, &mut waits).await;
	}
	unenroll_queued(relay).await;
	if registration_pending(relay.ledger) {
		waits.extend(token_change(relay, TokenChange::Register));
	} else if relay.ledger.orphans_pending() {
		waits.extend(token_change(relay, TokenChange::DeleteOrphans));
	}
	waits
}

fn finish_stops<D: Device>(device: &D, relay: &Relay<D>) -> bool {
	let kept = device.kept_stop();
	let finished = relay.kill_switch.retried(kept);
	if finished && kept.is_some() {
		device.keep_stop(None);
	}
	finished
}

async fn look_up<D: Device>(
	device: &D,
	relay: &'static Relay<D>,
	profile_id: &str,
	waits: &mut TokenWaits,
) {
	let Some(mut ledger) = loaded(device, relay, profile_id) else {
		return;
	};
	let (Some(record), Some(server)) = (
		ledger
			.lookup_due(relay.ledger, device.now_seconds())
			.and_then(helper_record),
		relay.server,
	) else {
		return;
	};
	let looked_up = GatedServer::new(server, relay.kill_switch)
		.lookup(&record)
		.await;
	let answer = gated_lookup(relay.kill_switch, looked_up);
	let Ok(effects) = ledger.after_lookup(
		answer,
		relay.kill_switch,
		profile_id,
		device.now_seconds(),
	) else {
		return;
	};
	if !device.store(profile_id, &ledger) {
		return;
	}
	execute(device, relay, effects, waits).await;
}

pub(super) fn stop_on<S: Store, D: Shutdown>(
	kill_switch: &KillSwitch<'_, S, D>,
	error: &PushError,
) {
	if let Some(stop) = error.stop() {
		kill_switch.fire_on(stop);
	}
}

fn gated_lookup<S: Store>(
	kill_switch: &HelperKillSwitch<S>,
	looked_up: Result<Registration, Gated>,
) -> LookupAnswer {
	match looked_up {
		Ok(registration) => lookup_answer(Ok(registration)),
		Err(Gated::Refused) => LookupAnswer::Transient {
			retry_after_seconds: None,
		},
		Err(Gated::Failed(error)) => {
			stop_on(kill_switch, &error);
			lookup_answer(Err(error))
		}
	}
}

fn gated_unenroll<S: Store>(
	kill_switch: &HelperKillSwitch<S>,
	unenrolled: Result<(), Gated>,
) -> UnenrollAnswer {
	let error = match unenrolled {
		Ok(()) => return UnenrollAnswer::Done,
		Err(Gated::Refused) => return UnenrollAnswer::Retry,
		Err(Gated::Failed(error)) => error,
	};
	stop_on(kill_switch, &error);
	match error {
		PushError::Gone => UnenrollAnswer::Gone,
		PushError::CredentialRejected => UnenrollAnswer::CredentialRejected,
		PushError::Verification(_) => match error.stop() {
			Some(Stop::Outdated) => UnenrollAnswer::Outdated,
			Some(_) | None => UnenrollAnswer::Unverified,
		},
		PushError::Request(_)
		| PushError::DestinationRejected
		| PushError::Conflict(_) => UnenrollAnswer::Refused,
		PushError::Transient(_) => UnenrollAnswer::Retry,
	}
}

async fn unenroll<D: Device>(
	relay: &Relay<D>,
	record: &RelayRecord,
) -> UnenrollAnswer {
	let Some(server) = relay.server else {
		return UnenrollAnswer::Retry;
	};
	let unenrolled = GatedServer::new(server, relay.kill_switch)
		.unenroll(&Record {
			p256dh: record.p256dh.clone(),
			credential: record.credential.clone(),
		})
		.await;
	gated_unenroll(relay.kill_switch, unenrolled)
}

async fn unenroll_now<D: Device>(relay: &Relay<D>, enrollment: Enrollment) {
	if helper_record(enrollment.clone()).is_none() {
		return;
	}
	let record = enrollment.record();
	match unenroll(relay, &record).await {
		UnenrollAnswer::Done
		| UnenrollAnswer::Gone
		| UnenrollAnswer::CredentialRejected
		| UnenrollAnswer::Refused => {
			relay.ledger.record_unenrolled(&record).ok();
		}
		UnenrollAnswer::Retry
		| UnenrollAnswer::Unverified
		| UnenrollAnswer::Outdated => {}
	}
}

async fn unenroll_queued<D: Device>(relay: &Relay<D>) {
	let mut unenrolls = Maintenance::new(relay.kill_switch).unenrolls();
	while let Some(record) = unenrolls.next_record() {
		let answer = unenroll(relay, &record).await;
		unenrolls.answered(&record, answer);
	}
}

fn token_change<D: Device>(
	relay: &'static Relay<D>,
	change: TokenChange,
) -> Option<oneshot::Receiver<RelayOutcome>> {
	let spawner = relay.device.spawner();
	let registrar = relay.registrar;
	let device = relay.device.clone();
	let answer = match change {
		TokenChange::Register => detached(&spawner, async move {
			let _held = device.hold().await;
			registrar.register().await
		}),
		TokenChange::DeleteOrphans => detached(&spawner, async move {
			let _held = device.hold().await;
			registrar.delete_orphans().await
		}),
		TokenChange::Adopt(token) => {
			let target = relay.ledger.target()?;
			detached(&spawner, async move {
				let _held = device.hold().await;
				registrar.adopt(&target, &token).await
			})
		}
	};
	Some(answer)
}

async fn execute<D: Device>(
	device: &D,
	relay: &'static Relay<D>,
	effects: Vec<Effect>,
	waits: &mut TokenWaits,
) -> bool {
	let mut every_link_opened = true;
	for effect in effects {
		match effect {
			Effect::GrindrToken(change) => {
				waits.extend(token_change(relay, change));
			}
			Effect::Unenroll(enrollment) => {
				unenroll_now(relay, enrollment).await;
			}
			Effect::Open(link) => {
				let opened = device.open(link).await;
				every_link_opened &= opened;
			}
			Effect::StoppedNotice => device.notify(Notice::Stopped),
			Effect::OutdatedNotice => device.notify(Notice::Outdated),
			Effect::DamagedNotice => device.notify(Notice::Damaged),
		}
	}
	every_link_opened
}

async fn published<D: Device>(device: &D) -> HelperState {
	let availability = match reach(device) {
		Reach::NotApplicable => Availability::NotApplicable,
		Reach::Unavailable => Availability::Unavailable,
		Reach::Ready(relay) => {
			let ledger = match device.signed_in_profile() {
				Some(profile_id) => noticed(device, relay, &profile_id),
				None => Some(HelperLedger::new()),
			};
			match ledger {
				Some(ledger) => Availability::Available {
					installed: device.helper_installed().await,
					view: ledger.view(),
				},
				None => Availability::Unavailable,
			}
		}
	};
	let state = state_of(availability);
	device.publish(state);
	state
}

fn loaded<D: Device>(
	device: &D,
	relay: &Relay<D>,
	profile_id: &str,
) -> Option<HelperLedger> {
	let mut ledger = match device.load(profile_id) {
		Ok(ledger) => ledger,
		Err(LoadFailure::Unreadable) => return None,
		Err(LoadFailure::Undecodable) => {
			let fresh = HelperLedger::new();
			if !device.store(profile_id, &fresh) {
				return None;
			}
			device.notify(Notice::Damaged);
			fresh
		}
	};
	if let Some(setup) = device.aborted_setup() {
		ledger.abort_setup(setup);
	}
	reconcile(relay, &ledger, profile_id);
	Some(ledger)
}

fn reconcile<D: Device>(
	relay: &Relay<D>,
	ledger: &HelperLedger,
	profile_id: &str,
) {
	if relay.ledger.instance().is_none() {
		return;
	}
	let unowned = !ledger.has_account()
		|| relay.ledger.profile_id().as_deref() != Some(profile_id);
	let stop = ledger
		.stopped()
		.or_else(|| unowned.then_some(Stop::Damaged));
	if let Some(stop) = stop {
		relay.kill_switch.fire_on(stop);
	}
}

fn recorded_stop<S: Store>(ledger: &relay_protocol::Ledger<S>) -> Option<Stop> {
	Stop::of_wire(&ledger.store().string(STOP_KEY)?)
}

fn noticed<D: Device>(
	device: &D,
	relay: &Relay<D>,
	profile_id: &str,
) -> Option<HelperLedger> {
	let mut ledger = loaded(device, relay, profile_id)?;
	let Some(stop) = recorded_stop(relay.ledger) else {
		return Some(ledger);
	};
	let effects = ledger.stopped_by(stop, device.now_seconds());
	if !effects.is_empty() && !device.store(profile_id, &ledger) {
		return Some(ledger);
	}
	relay.ledger.take_stop().ok();
	for effect in effects {
		match effect {
			Effect::StoppedNotice => device.notify(Notice::Stopped),
			Effect::OutdatedNotice => device.notify(Notice::Outdated),
			Effect::DamagedNotice => device.notify(Notice::Damaged),
			Effect::Open(_) | Effect::GrindrToken(_) | Effect::Unenroll(_) => {}
		}
	}
	Some(ledger)
}

fn stored<D: Device>(
	device: &D,
	profile_id: &str,
	ledger: &HelperLedger,
) -> Result<(), AppError> {
	if device.store(profile_id, ledger) {
		Ok(())
	} else {
		Err(failed())
	}
}

fn failed() -> AppError {
	AppError::Push(AppPushError::Failed)
}

#[cfg(test)]
mod tests;
