use std::ptr;
use std::time::Duration;

use push_client::{
	Anchors, Credential, CustomAnchors, PushError, Record, Registration,
	Transient, VerificationFailure,
};
use push_helper_link::HelperView;
use relay_protocol::{Edit, Stop, STOP_RETRY_SECONDS};

use super::*;
use crate::api::push::helper::test_support::{
	alone_in_the_grindr_lane, custom_push_server, custom_server_wire,
	official_push_server, FakeDevice, APP_KEY, FCM_TOKEN, NOW, P256DH, PROFILE,
	VAPID_KEY,
};

const NEW_TOKEN: &str = "fid:APA91bNew";

fn helper_record() -> Record {
	Record {
		p256dh: P256DH.to_owned(),
		credential: Credential::AppKey(APP_KEY.to_owned()),
	}
}

fn paired_and_registered(device: &FakeDevice) {
	device.paired(Some(FCM_TOKEN));
	device.relay().ledger.record_registered(FCM_TOKEN).unwrap();
}

fn view(device: &FakeDevice) -> HelperView {
	device.ledger().view()
}

fn sent_paths(device: &FakeDevice) -> Vec<String> {
	device
		.0
		.grindr
		.0
		.sent()
		.into_iter()
		.map(|request| format!("{} {}", request.method, request.path))
		.collect()
}

#[tokio::test]
async fn every_flow_shares_one_ledger_and_one_registrar_per_process() {
	let device = FakeDevice::new();
	let first = device.relay();
	state(&device).await;
	foregrounded(&device).await;
	let second = device.relay();
	assert!(ptr::eq(first, second));
	assert!(ptr::eq(first.ledger, second.ledger));
	assert!(ptr::eq(first.kill_switch, second.kill_switch));
	assert!(ptr::eq(first.registrar, second.registrar));
	assert_eq!(device.0.shelf.opened(), 1);
}

#[tokio::test]
async fn a_ledger_that_could_not_open_is_opened_at_the_next_flow() {
	let device = FakeDevice::new();
	device
		.0
		.store_available
		.store(false, std::sync::atomic::Ordering::SeqCst);
	assert_eq!(state(&device).await, HelperState::Unavailable);
	device
		.0
		.store_available
		.store(true, std::sync::atomic::Ordering::SeqCst);
	assert_eq!(state(&device).await, HelperState::Off);
	assert_eq!(state(&device).await, HelperState::Off);
	assert_eq!(device.0.shelf.opened(), 1);
}

#[tokio::test]
async fn a_build_the_helper_does_not_serve_never_opens_the_ledger() {
	let device = FakeDevice::new();
	device
		.0
		.applicable
		.store(false, std::sync::atomic::Ordering::SeqCst);
	assert_eq!(state(&device).await, HelperState::NotApplicable);
	foregrounded(&device).await;
	assert_eq!(device.0.shelf.opened(), 0);
}

#[tokio::test]
async fn a_lookup_waits_behind_an_unfinished_stop_and_never_reaches_the_server()
{
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	let relay = device.relay();
	relay.ledger.begin_stop(Stop::Unverified).unwrap();
	device.0.shelf.refuse_writes(true);
	foregrounded(&device).await;
	assert_eq!(device.0.script.looked_up(), []);
	assert!(relay.kill_switch.unfinished());
	device.0.shelf.refuse_writes(false);
	foregrounded(&device).await;
	assert!(!relay.kill_switch.unfinished());
	assert!(!relay.ledger.paired());
}

#[tokio::test]
async fn a_lookup_that_fails_its_security_check_stops_fast_mode_once() {
	let _lane = alone_in_the_grindr_lane().await;
	for (failure, stopped, notice, published) in [
		(
			VerificationFailure::KeysBinding,
			HelperView::Stopped,
			Notice::Stopped,
			HelperState::Stopped,
		),
		(
			VerificationFailure::DigestNotAllowed,
			HelperView::Outdated,
			Notice::Outdated,
			HelperState::Outdated,
		),
	] {
		let device = FakeDevice::new();
		paired_and_registered(&device);
		device
			.0
			.script
			.answer_lookup(Err(PushError::Verification(failure)));
		foregrounded(&device).await;
		let relay = device.relay();
		assert_eq!(device.0.script.looked_up(), [helper_record()]);
		assert!(!relay.ledger.paired(), "{failure:?}");
		assert!(!relay.kill_switch.unfinished(), "{failure:?}");
		assert_eq!(view(&device), stopped, "{failure:?}");
		assert_eq!(device.notices(), [notice], "{failure:?}");
		assert_eq!(device.last_published(), Some(published), "{failure:?}");
		assert_eq!(
			sent_paths(&device),
			["DELETE /v3/push-tokens/fid%3AAPA91bX"],
			"{failure:?}"
		);
		assert_eq!(relay.ledger.orphans(), None, "{failure:?}");
		foregrounded(&device).await;
		assert_eq!(device.0.script.looked_up().len(), 1, "{failure:?}");
		assert_eq!(device.notices(), [notice], "{failure:?}");
	}
}

#[tokio::test]
async fn an_unenroll_that_fails_its_security_check_stops_fast_mode_too() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	let relay = device.relay();
	let earlier = relay_protocol::RelayRecord {
		p256dh: "BEarlierKey".to_owned(),
		credential: Credential::AppKey("earlier-app-key".to_owned()),
	};
	relay.ledger.queue_unenroll(&earlier).unwrap();
	device
		.0
		.script
		.answer_lookup(Ok(Registration::Ready(FCM_TOKEN.to_owned())));
	device.0.script.answer_unenroll(Err(PushError::Verification(
		VerificationFailure::KeysMismatch,
	)));
	foregrounded(&device).await;
	assert_eq!(device.0.script.unenrolled().len(), 1);
	assert!(!relay.ledger.paired());
	assert_eq!(view(&device), HelperView::Stopped);
	assert_eq!(device.notices(), [Notice::Stopped]);
	assert_eq!(device.last_published(), Some(HelperState::Stopped));
}

#[tokio::test]
async fn a_damaged_ledger_stops_a_paired_helper_once() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.0.shelf.damage();
	foregrounded(&device).await;
	let relay = device.relay();
	assert!(!relay.kill_switch.unfinished());
	assert!(!relay.ledger.paired());
	assert_eq!(view(&device), HelperView::Damaged);
	assert_eq!(device.notices(), [Notice::Damaged]);
	assert_eq!(device.last_published(), Some(HelperState::Damaged));
	assert_eq!(device.0.script.looked_up(), []);
	foregrounded(&device).await;
	assert_eq!(device.notices(), [Notice::Damaged]);
}

#[tokio::test]
async fn launching_foregrounding_and_the_stop_retry_task_each_finish_a_stop() {
	for trigger in ["launched", "foregrounded", "refreshed"] {
		let device = FakeDevice::new();
		*device.0.profile.lock().unwrap() = None;
		let relay = device.relay();
		relay.ledger.begin_stop(Stop::Unverified).unwrap();
		match trigger {
			"launched" => launched(&device).await,
			"foregrounded" => foregrounded(&device).await,
			_ => assert!(refreshed(&device).await),
		}
		assert!(!relay.kill_switch.unfinished(), "{trigger}");
		assert_eq!(relay.ledger.unfinished_stop(), None, "{trigger}");
	}
}

#[tokio::test]
async fn a_launch_asks_again_for_the_refresh_an_unfinished_stop_waits_for() {
	let device = FakeDevice::new();
	let relay = device.relay();
	let due = NOW + 300;
	relay
		.ledger
		.store()
		.edit(vec![Edit::PutLong {
			key: "stop_retry_due".to_owned(),
			value: due,
		}])
		.unwrap();
	relay.ledger.begin_stop(Stop::Unverified).unwrap();
	device.0.shelf.refuse_writes(true);
	launched(&device).await;
	assert_eq!(device.submitted().last(), Some(&due));
	device.0.shelf.refuse_writes(false);
	let before = device.submitted().len();
	launched(&device).await;
	assert!(!relay.kill_switch.unfinished());
	assert_eq!(device.submitted().len(), before);
}

#[tokio::test]
async fn a_stop_the_ledger_could_not_take_is_kept_outside_it_and_finished_later(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	let relay = device.relay();
	device.0.shelf.refuse_writes(true);
	device.0.script.answer_lookup(Err(PushError::Verification(
		VerificationFailure::KeysMismatch,
	)));
	foregrounded(&device).await;
	assert_eq!(device.kept(), Some(Stop::Unverified));
	assert_eq!(device.submitted().last(), Some(&(NOW + STOP_RETRY_SECONDS)));
	assert_eq!(relay.ledger.unfinished_stop(), None);
	assert!(relay.ledger.paired());
	assert_eq!(view(&device), HelperView::Stopped);
	device.0.shelf.refuse_writes(false);
	assert!(refreshed(&device).await);
	assert_eq!(device.kept(), None);
	assert!(!relay.ledger.paired());
	assert!(!relay.kill_switch.unfinished());
	assert_eq!(device.notices(), [Notice::Stopped]);
}

#[tokio::test(start_paused = true)]
async fn a_registration_the_caller_stops_waiting_for_still_lands() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	device.paired(Some(FCM_TOKEN));
	device
		.0
		.grindr
		.0
		.set_delay(TOKEN_WAIT + Duration::from_secs(10));
	let started = tokio::time::Instant::now();
	foregrounded(&device).await;
	assert_eq!(started.elapsed(), TOKEN_WAIT);
	let relay = device.relay();
	assert!(!relay.ledger.registered().contains(FCM_TOKEN));
	assert_eq!(device.0.grindr.0.answered(), 0);
	tokio::time::sleep(Duration::from_secs(15)).await;
	assert_eq!(device.0.grindr.0.answered(), 1);
	assert!(relay.ledger.registered().contains(FCM_TOKEN));
	assert_eq!(sent_paths(&device), ["POST /v3/gcm-push-tokens"]);
}

#[tokio::test]
async fn a_lookup_token_that_changed_is_registered_before_the_old_one_is_deleted(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device
		.0
		.script
		.answer_lookup(Ok(Registration::Ready(NEW_TOKEN.to_owned())));
	foregrounded(&device).await;
	let relay = device.relay();
	assert_eq!(relay.ledger.fcm_token().as_deref(), Some(NEW_TOKEN));
	assert!(relay.ledger.registered().contains(NEW_TOKEN));
	assert_eq!(
		sent_paths(&device),
		[
			"POST /v3/gcm-push-tokens",
			"DELETE /v3/push-tokens/fid%3AAPA91bX"
		]
	);
}

#[tokio::test]
async fn turning_off_deletes_at_grindr_unenrolls_through_the_gate_and_tells_the_helper(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.0.script.answer_unenroll(Ok(()));
	assert_eq!(turn_off(&device).await.unwrap(), HelperState::Off);
	let relay = device.relay();
	assert_eq!(
		sent_paths(&device),
		["DELETE /v3/push-tokens/fid%3AAPA91bX"]
	);
	assert_eq!(device.0.script.unenrolled(), [helper_record()]);
	assert_eq!(device.0.opened.lock().unwrap().len(), 1);
	assert!(!relay.ledger.paired());
	assert!(relay.ledger.orphaned_records().is_empty());
	assert_eq!(relay.ledger.orphans(), None);
}

#[tokio::test]
async fn an_unenroll_that_did_not_reach_the_server_goes_out_at_the_next_foreground(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device
		.0
		.script
		.answer_unenroll(Err(PushError::Transient(Transient::Network)));
	turn_off(&device).await.unwrap();
	let relay = device.relay();
	assert_eq!(relay.ledger.orphaned_records().len(), 1);
	device.0.script.answer_unenroll(Ok(()));
	foregrounded(&device).await;
	assert_eq!(
		device.0.script.unenrolled(),
		[helper_record(), helper_record()]
	);
	assert!(relay.ledger.orphaned_records().is_empty());
}

#[tokio::test]
async fn turning_on_opens_a_pair_link_only_once_the_helper_is_installed() {
	let device = FakeDevice::new();
	device
		.0
		.installed
		.store(false, std::sync::atomic::Ordering::SeqCst);
	assert_eq!(turn_on(&device).await.unwrap(), HelperState::NotInstalled);
	assert!(device.0.opened.lock().unwrap().is_empty());
	device
		.0
		.installed
		.store(true, std::sync::atomic::Ordering::SeqCst);
	assert_eq!(turn_on(&device).await.unwrap(), HelperState::Pairing);
	assert_eq!(device.0.opened.lock().unwrap().len(), 1);
	assert_eq!(view(&device), HelperView::Pairing);
	assert_eq!(cancel(&device).await.unwrap(), HelperState::Off);
	assert_eq!(device.ledger(), push_helper_link::HelperLedger::new());
}

#[tokio::test]
async fn turning_on_while_signed_out_is_refused() {
	let device = FakeDevice::new();
	*device.0.profile.lock().unwrap() = None;
	assert!(matches!(turn_on(&device).await, Err(AppError::NotSignedIn)));
	assert!(device.0.opened.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_answer_no_pairing_key_opens_changes_nothing() {
	let device = FakeDevice::new();
	turn_on(&device).await.unwrap();
	let before = device.ledger();
	receive(&device, "opengrind://push-helper?v=1&m=AAAA").await;
	assert_eq!(device.ledger(), before);
	assert!(!device.relay().ledger.paired());
	assert!(device.notices().is_empty());
}

const FLOWS: [&str; 8] = [
	"state",
	"turn_on",
	"cancel",
	"turn_off",
	"receive",
	"launched",
	"foregrounded",
	"refreshed",
];

async fn run_flow(device: &FakeDevice, flow: &str) {
	match flow {
		"state" => {
			state(device).await;
		}
		"turn_on" => {
			turn_on(device).await.ok();
		}
		"cancel" => {
			cancel(device).await.ok();
		}
		"turn_off" => {
			turn_off(device).await.ok();
		}
		"receive" => {
			receive(device, "opengrind://push-helper?v=1&m=AAAA").await;
		}
		"launched" => launched(device).await,
		"foregrounded" => foregrounded(device).await,
		_ => {
			refreshed(device).await;
		}
	}
}

fn every_hold_ended(device: &FakeDevice) -> bool {
	let holds = &device.0.holds;
	holds.live() == 0 && holds.ended() == holds.begun()
}

#[tokio::test]
async fn every_flow_does_its_storage_and_network_work_inside_a_background_task()
{
	let _lane = alone_in_the_grindr_lane().await;
	for (flow, slow) in FLOWS
		.into_iter()
		.flat_map(|flow| [(flow, false), (flow, true)])
	{
		let device = FakeDevice::new();
		device
			.0
			.slow_holds
			.store(slow, std::sync::atomic::Ordering::SeqCst);
		paired_and_registered(&device);
		device
			.0
			.script
			.answer_lookup(Ok(Registration::Ready(NEW_TOKEN.to_owned())));
		device.0.script.answer_unenroll(Ok(()));
		device.0.holds.forget_unheld();
		run_flow(&device, flow).await;
		assert!(device.0.holds.begun() >= 1, "{flow} {slow}");
		assert!(every_hold_ended(&device), "{flow} {slow}");
		assert_eq!(device.0.holds.unheld(), 0, "{flow} {slow}");
	}
}

#[tokio::test]
async fn a_flow_that_returns_early_still_ends_its_background_task() {
	let signed_out = FakeDevice::new();
	*signed_out.0.profile.lock().unwrap() = None;
	assert!(turn_on(&signed_out).await.is_err());
	assert!(turn_off(&signed_out).await.is_err());
	receive(&signed_out, "opengrind://push-helper?v=1&m=AAAA").await;
	let missing = FakeDevice::new();
	missing
		.0
		.store_available
		.store(false, std::sync::atomic::Ordering::SeqCst);
	assert_eq!(turn_on(&missing).await.unwrap(), HelperState::Unavailable);
	assert!(!refreshed(&missing).await);
	assert_eq!(signed_out.0.holds.begun(), 3);
	assert_eq!(missing.0.holds.begun(), 2);
	assert!(every_hold_ended(&signed_out));
	assert!(every_hold_ended(&missing));
}

#[tokio::test(start_paused = true)]
async fn a_flow_dropped_while_it_waits_still_ends_its_background_task() {
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.0.script.delay_lookups(Duration::from_secs(60));
	assert!(tokio::time::timeout(
		Duration::from_secs(1),
		foregrounded(&device)
	)
	.await
	.is_err());
	assert_eq!(device.0.script.looked_up().len(), 1);
	assert!(device.0.holds.begun() >= 1);
	assert!(every_hold_ended(&device));
}

#[tokio::test]
async fn a_stop_that_leaves_orphans_asks_for_a_refresh_right_away() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.0.grindr.0.set_status(500);
	let relay = device.relay();
	relay.kill_switch.fire_on(Stop::Unverified);
	assert_eq!(device.submitted(), [NOW]);
	assert!(relay.ledger.orphans_pending());
}

#[tokio::test]
async fn the_refresh_task_deletes_the_orphans_a_stop_left_behind() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.0.grindr.0.set_status(500);
	let relay = device.relay();
	relay.kill_switch.fire_on(Stop::Unverified);
	assert!(!refreshed(&device).await);
	assert!(relay.ledger.orphans_pending());
	assert_eq!(device.submitted().last(), Some(&NOW));
	device.0.grindr.0.set_status(200);
	assert!(refreshed(&device).await);
	assert_eq!(relay.ledger.orphans(), None);
	assert!(sent_paths(&device)
		.iter()
		.all(|sent| sent == "DELETE /v3/push-tokens/fid%3AAPA91bX"));
}

#[tokio::test]
async fn a_failed_delete_after_turning_off_asks_for_a_refresh() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.0.grindr.0.set_status(500);
	device.0.script.answer_unenroll(Ok(()));
	turn_off(&device).await.unwrap();
	assert!(device.relay().ledger.orphans_pending());
	assert_eq!(device.submitted(), [NOW]);
}

#[tokio::test]
async fn the_refresh_is_asked_for_at_the_earliest_time_anything_waits_for() {
	let device = FakeDevice::new();
	let relay = device.relay();
	schedule_refresh(&device, relay.ledger, None);
	assert!(device.submitted().is_empty());
	schedule_refresh(&device, relay.ledger, Some(NOW + 900));
	assert_eq!(device.submitted(), [NOW + 900]);
	relay
		.ledger
		.store()
		.edit(vec![Edit::PutLong {
			key: "stop_retry_due".to_owned(),
			value: NOW + 600,
		}])
		.unwrap();
	schedule_refresh(&device, relay.ledger, Some(NOW + 900));
	assert_eq!(device.submitted().last(), Some(&(NOW + 600)));
	device.paired(Some(FCM_TOKEN));
	relay.ledger.forget(None).unwrap();
	schedule_refresh(&device, relay.ledger, Some(NOW + 900));
	assert_eq!(device.submitted().last(), Some(&NOW));
}

#[tokio::test]
async fn a_damaged_ledger_cancels_a_pairing_in_progress_and_a_retry_in_the_same_second_starts(
) {
	let device = FakeDevice::new();
	assert_eq!(turn_on(&device).await.unwrap(), HelperState::Pairing);
	let aborted = device.ledger().setup().unwrap();
	device.0.shelf.damage();
	foregrounded(&device).await;
	assert_eq!(*device.0.aborted.lock().unwrap(), Some(aborted));
	assert_eq!(view(&device), HelperView::Off);
	assert_eq!(state(&device).await, HelperState::Off);
	assert_eq!(turn_on(&device).await.unwrap(), HelperState::Pairing);
	assert_eq!(*device.0.aborted.lock().unwrap(), None);
	assert_eq!(state(&device).await, HelperState::Pairing);
}

#[tokio::test]
async fn a_retry_after_the_clock_went_back_still_starts() {
	let device = FakeDevice::new();
	turn_on(&device).await.unwrap();
	device.0.shelf.damage();
	foregrounded(&device).await;
	device
		.0
		.now
		.store(NOW - 3_600, std::sync::atomic::Ordering::SeqCst);
	assert_eq!(turn_on(&device).await.unwrap(), HelperState::Pairing);
	foregrounded(&device).await;
	assert_eq!(state(&device).await, HelperState::Pairing);
}

#[tokio::test]
async fn turning_on_pairs_the_helper_with_the_builds_server() {
	for (server, paired_with) in [
		(official_push_server(), serde_json::json!("official")),
		(custom_push_server(), custom_server_wire()),
	] {
		let device = FakeDevice::new();
		*device.0.push_server.lock().unwrap() = server;
		assert_eq!(turn_on(&device).await.unwrap(), HelperState::Pairing);
		let stored: serde_json::Value =
			serde_json::from_slice(&device.ledger().to_stored()).unwrap();
		assert_eq!(stored["pairing"]["pending"]["server"], paired_with);
	}
}

#[tokio::test]
async fn a_build_whose_custom_server_keys_do_not_parse_cannot_turn_on() {
	let device = FakeDevice::new();
	let mut server = custom_push_server();
	server.anchors = Anchors::Custom(CustomAnchors {
		relay_key: "04",
		vapid_key: VAPID_KEY,
		#[cfg(feature = "push-e2e")]
		extra_root: None,
	});
	*device.0.push_server.lock().unwrap() = server;
	assert!(turn_on(&device).await.is_err());
	assert_eq!(state(&device).await, HelperState::Off);
	assert!(device.0.opened.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_pairing_started_before_a_recorded_abort_is_cancelled_when_next_loaded(
) {
	let device = FakeDevice::new();
	turn_on(&device).await.unwrap();
	*device.0.aborted.lock().unwrap() = device.ledger().setup();
	assert_eq!(state(&device).await, HelperState::Off);
	assert_eq!(device.0.opened.lock().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_foreground_finishes_a_stop_while_turning_off_waits_for_grindr() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.0.grindr.0.set_delay(Duration::from_secs(15));
	device.0.script.answer_unenroll(Ok(()));
	let turning_off = tokio::spawn({
		let device = device.clone();
		async move { turn_off(&device).await }
	});
	tokio::time::sleep(Duration::from_secs(1)).await;
	assert_eq!(
		sent_paths(&device),
		["DELETE /v3/push-tokens/fid%3AAPA91bX"]
	);
	let relay = device.relay();
	relay.ledger.begin_stop(Stop::Unverified).unwrap();
	let foreground = tokio::spawn({
		let device = device.clone();
		async move { foregrounded(&device).await }
	});
	tokio::time::sleep(Duration::from_secs(1)).await;
	assert!(!relay.kill_switch.unfinished());
	assert!(!turning_off.is_finished());
	assert_eq!(turning_off.await.unwrap().unwrap(), HelperState::Off);
	foreground.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_trigger_that_cannot_get_the_flow_lock_gives_up_and_the_next_one_works(
) {
	let device = FakeDevice::new();
	let relay = device.relay();
	relay.ledger.begin_stop(Stop::Unverified).unwrap();
	let due = NOW + 300;
	relay
		.ledger
		.store()
		.edit(vec![Edit::PutLong {
			key: "stop_retry_due".to_owned(),
			value: due,
		}])
		.unwrap();
	let busy = device.home().flow.lock().await;
	for trigger in ["launched", "foregrounded", "refreshed"] {
		let started = tokio::time::Instant::now();
		let gave_up = tokio::time::timeout(Duration::from_secs(60), async {
			match trigger {
				"launched" => launched(&device).await,
				"foregrounded" => foregrounded(&device).await,
				_ => assert!(!refreshed(&device).await),
			}
		})
		.await;
		assert!(gave_up.is_ok(), "{trigger}");
		assert_eq!(started.elapsed(), TRIGGER_LOCK_WAIT, "{trigger}");
		assert!(relay.kill_switch.unfinished(), "{trigger}");
	}
	assert!(device.0.published.lock().unwrap().is_empty());
	assert_eq!(device.submitted().last(), Some(&due));
	drop(busy);
	foregrounded(&device).await;
	assert!(!relay.kill_switch.unfinished());
	assert_eq!(device.last_published(), Some(HelperState::Off));
}

#[tokio::test(start_paused = true)]
async fn turning_off_answers_within_the_token_wait_and_a_slower_delete_still_lands(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.0.grindr.0.set_delay(Duration::from_secs(60));
	device.0.script.answer_unenroll(Ok(()));
	let started = tokio::time::Instant::now();
	assert_eq!(turn_off(&device).await.unwrap(), HelperState::Off);
	assert_eq!(started.elapsed(), TOKEN_WAIT);
	assert_eq!(device.0.grindr.0.answered(), 0);
	tokio::time::sleep(Duration::from_secs(41)).await;
	assert_eq!(device.0.grindr.0.answered(), 1);
	assert_eq!(device.relay().ledger.orphans(), None);
}

#[tokio::test]
async fn a_stop_one_phone_could_not_record_stays_with_that_phone() {
	let _lane = alone_in_the_grindr_lane().await;
	let stuck = FakeDevice::new();
	paired_and_registered(&stuck);
	stuck.0.shelf.refuse_writes(true);
	stuck.relay().kill_switch.fire_on(Stop::Unverified);
	assert!(stuck.relay().kill_switch.unfinished());
	let other = FakeDevice::new();
	assert!(!other.relay().kill_switch.unfinished());
}

#[tokio::test]
async fn a_recorded_abort_of_an_earlier_setup_leaves_a_newer_one_alone() {
	let device = FakeDevice::new();
	turn_on(&device).await.unwrap();
	let earlier = device.ledger().setup().unwrap();
	cancel(&device).await.unwrap();
	turn_on(&device).await.unwrap();
	*device.0.aborted.lock().unwrap() = Some(earlier);
	assert_eq!(state(&device).await, HelperState::Pairing);
	assert_ne!(device.ledger().setup(), Some(earlier));
}

fn recorded(device: &FakeDevice) -> Option<String> {
	device.relay().ledger.store().string("stop")
}

#[tokio::test]
async fn a_stop_is_taken_from_the_relay_only_once_the_helper_ledger_kept_it() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.0.shelf.damage();
	device
		.0
		.store_fails
		.store(true, std::sync::atomic::Ordering::SeqCst);
	foregrounded(&device).await;
	assert_eq!(recorded(&device).as_deref(), Some("damaged"));
	assert_eq!(view(&device), HelperView::Paired);
	assert!(device.notices().is_empty());
	device
		.0
		.store_fails
		.store(false, std::sync::atomic::Ordering::SeqCst);
	assert_eq!(state(&device).await, HelperState::Damaged);
	assert_eq!(recorded(&device), None);
	assert_eq!(view(&device), HelperView::Damaged);
	assert_eq!(device.notices(), [Notice::Damaged]);
}

#[tokio::test]
async fn an_answer_first_takes_a_stop_fired_elsewhere_into_the_helper_ledger() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.relay().kill_switch.fire_on(Stop::Unverified);
	assert_eq!(view(&device), HelperView::Paired);
	receive(&device, "opengrind://push-helper?v=1&m=AAAA").await;
	assert_eq!(view(&device), HelperView::Stopped);
	assert_eq!(device.notices(), [Notice::Stopped]);
	assert_eq!(recorded(&device), None);
}

#[tokio::test]
async fn a_stopped_helper_ledger_stops_a_relay_pairing_that_outlived_it() {
	let _lane = alone_in_the_grindr_lane().await;
	for stop in [Stop::Unverified, Stop::Outdated, Stop::Damaged] {
		let device = FakeDevice::new();
		paired_and_registered(&device);
		let mut ledger = device.ledger();
		ledger.stopped_by(stop, NOW);
		device
			.0
			.ledgers
			.lock()
			.unwrap()
			.insert(PROFILE.to_owned(), ledger);
		foregrounded(&device).await;
		let relay = device.relay();
		assert!(!relay.ledger.paired(), "{stop:?}");
		assert!(!relay.kill_switch.unfinished(), "{stop:?}");
		assert!(device.notices().is_empty(), "{stop:?}");
	}
}

#[tokio::test]
async fn a_relay_pairing_no_helper_ledger_owns_is_stopped_as_damaged() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.0.ledgers.lock().unwrap().clear();
	foregrounded(&device).await;
	assert!(!device.relay().ledger.paired());
	assert_eq!(device.last_published(), Some(HelperState::Off));
}

#[tokio::test]
async fn an_undecodable_helper_ledger_never_reads_as_off_while_the_relay_is_live(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	*device.0.load_failure.lock().unwrap() = Some(LoadFailure::Undecodable);
	foregrounded(&device).await;
	assert!(!device.relay().ledger.paired());
	assert_eq!(device.notices(), [Notice::Damaged]);
	assert_eq!(device.ledger(), push_helper_link::HelperLedger::new());
}

#[tokio::test]
async fn turning_on_waits_until_an_unfinished_stop_settles() {
	let device = FakeDevice::new();
	let relay = device.relay();
	relay.ledger.begin_stop(Stop::Unverified).unwrap();
	device.0.shelf.refuse_writes(true);
	assert_eq!(turn_on(&device).await.unwrap(), HelperState::Off);
	assert!(device.0.opened.lock().unwrap().is_empty());
	device.0.shelf.refuse_writes(false);
	assert_eq!(turn_on(&device).await.unwrap(), HelperState::Pairing);
}

#[tokio::test]
async fn a_keychain_that_cannot_be_read_or_written_turns_nothing_on() {
	let unreadable = FakeDevice::new();
	*unreadable.0.load_failure.lock().unwrap() = Some(LoadFailure::Unreadable);
	assert!(turn_on(&unreadable).await.is_err());
	assert!(unreadable.0.opened.lock().unwrap().is_empty());
	assert_eq!(state(&unreadable).await, HelperState::Unavailable);
	let unwritable = FakeDevice::new();
	unwritable
		.0
		.store_fails
		.store(true, std::sync::atomic::Ordering::SeqCst);
	assert!(turn_on(&unwritable).await.is_err());
	assert!(unwritable.0.opened.lock().unwrap().is_empty());
	assert!(every_hold_ended(&unreadable) && every_hold_ended(&unwritable));
}

#[tokio::test]
async fn a_refresh_that_cannot_open_the_ledger_asks_again_later() {
	let device = FakeDevice::new();
	device
		.0
		.store_available
		.store(false, std::sync::atomic::Ordering::SeqCst);
	assert!(!refreshed(&device).await);
	assert_eq!(device.submitted(), [NOW + STOP_RETRY_SECONDS]);
}

#[tokio::test]
async fn a_registration_that_failed_asks_for_a_refresh_that_registers_it() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	device.paired(Some(FCM_TOKEN));
	device.0.grindr.0.set_status(500);
	foregrounded(&device).await;
	let relay = device.relay();
	assert!(relay.ledger.registration_due());
	assert_eq!(
		device.submitted().last(),
		Some(&(NOW + relay_protocol::CHECK_SPACING_SECONDS))
	);
	device.0.grindr.0.set_status(200);
	assert!(refreshed(&device).await);
	assert!(relay.ledger.registered().contains(FCM_TOKEN));
}

#[tokio::test]
async fn a_flow_dropped_while_its_background_task_is_still_being_granted_leaves_none_open(
) {
	let device = FakeDevice::new();
	device
		.0
		.slow_holds
		.store(true, std::sync::atomic::Ordering::SeqCst);
	let mut flow = Box::pin(foregrounded(&device));
	assert!(futures_poll_once(flow.as_mut()).is_pending());
	drop(flow);
	assert!(every_hold_ended(&device));
	foregrounded(&device).await;
	assert!(device.0.holds.begun() >= 1);
	assert!(every_hold_ended(&device));
}

fn futures_poll_once<F: std::future::Future>(
	future: std::pin::Pin<&mut F>,
) -> std::task::Poll<F::Output> {
	future.poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
}

#[tokio::test]
async fn a_pairing_broken_by_an_account_change_asks_for_no_more_refreshes() {
	let device = FakeDevice::new();
	device.paired(Some(FCM_TOKEN));
	let relay = device.relay();
	relay
		.ledger
		.mark_broken(
			relay_protocol::RelayBreak::AccountChanged,
			"official",
			None,
		)
		.unwrap();
	assert!(relay.ledger.registration_due());
	schedule_refresh(&device, relay.ledger, None);
	assert!(device.submitted().is_empty());
}
