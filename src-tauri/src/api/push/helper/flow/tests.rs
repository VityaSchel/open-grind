use std::ptr;
use std::time::Duration;

use push_client::{
	Anchors, Credential, CustomAnchors, PushError, Record, Registration,
	Transient, VerificationFailure,
};
use push_helper_link::fixtures::FakeHelper;
use push_helper_link::{HelperServer, HelperView};
use relay_protocol::{Edit, Stop, STOP_RETRY_SECONDS};

use super::{released as released_by, *};
use crate::api::push::helper::test_support::{
	alone_in_the_grindr_lane, custom_push_server, custom_server_wire,
	official_push_server, test_relay_key, FakeDevice, APP_KEY, AWAITING_SETUP,
	FCM_TOKEN, NOW, P256DH, PROFILE, VAPID_KEY,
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
		device.sign_in(None);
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
async fn an_unenroll_refused_for_an_unapproved_image_at_turning_off_stays_queued_for_an_updated_build(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device
		.0
		.script
		.answer_unenroll(failed_check(VerificationFailure::DigestNotAllowed));
	turn_off(&device).await.unwrap();
	let relay = device.relay();
	assert_eq!(device.0.script.unenrolled(), [helper_record()]);
	assert_eq!(
		relay.ledger.orphaned_records(),
		[helper_enrollment().record()].into()
	);
	a_lookup_later(&device);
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
	device.sign_in(None);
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

const CONVERSATION_TAP: &str = "opengrind://push?action=grindr%3A%2F%2Fconversation%3Fid%3D111%253A222%26senderId%3D222";

#[test]
fn a_tapped_notification_opens_its_chat_for_the_signed_in_profile_only() {
	let device = FakeDevice::new();
	device.sign_in(Some("111"));
	assert_eq!(
		tapped(&device, CONVERSATION_TAP).as_deref(),
		Some("grindr://conversation?id=111:222")
	);
	for elsewhere in [Some("333"), None] {
		device.sign_in(elsewhere);
		assert_eq!(tapped(&device, CONVERSATION_TAP), None);
	}
}

#[test]
fn an_officially_signed_build_ignores_links_from_the_helper() {
	let device = FakeDevice::new();
	device.sign_in(Some("111"));
	device
		.0
		.applicable
		.store(false, std::sync::atomic::Ordering::SeqCst);
	for url in [
		CONVERSATION_TAP,
		"opengrind://push?action=grindr%3A%2F%2Ftaps-inbox",
	] {
		assert_eq!(tapped(&device, url), None, "{url}");
	}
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
	signed_out.sign_in(None);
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
		assert_eq!(started.elapsed(), LOCK_WAIT, "{trigger}");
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

async fn released(
	device: &FakeDevice,
	ended: Option<&str>,
) -> Option<Releasing<'static>> {
	released_by(device, ended, Instant::now() + TOKEN_WAIT).await
}

const OTHER: &str = "5678";

#[tokio::test]
async fn signing_out_tears_down_the_pairing_so_nothing_of_it_reaches_the_next_account(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.0.script.answer_unenroll(Ok(()));
	released(&device, Some(PROFILE)).await;
	let relay = device.relay();
	let sent: Vec<(String, Option<String>)> = device
		.0
		.grindr
		.0
		.sent_while_signed_in()
		.into_iter()
		.map(|(request, signed_in)| {
			(format!("{} {}", request.method, request.path), signed_in)
		})
		.collect();
	assert_eq!(
		sent,
		[(
			"DELETE /v3/push-tokens/fid%3AAPA91bX".to_owned(),
			Some(PROFILE.to_owned())
		)]
	);
	assert_eq!(device.0.script.unenrolled(), [helper_record()]);
	assert!(!relay.ledger.paired());
	assert_eq!(relay.ledger.profile_id(), None);
	assert_eq!(relay.ledger.orphans(), None);
	assert!(relay.ledger.orphaned_records().is_empty());
	assert!(!device.0.ledgers.lock().unwrap().contains_key(PROFILE));
	assert!(every_hold_ended(&device));
	device.sign_in(Some(OTHER));
	foregrounded(&device).await;
	assert_eq!(device.0.grindr.0.sent().len(), 1);
	assert_eq!(device.last_published(), Some(HelperState::Off));
}

#[tokio::test(start_paused = true)]
async fn signing_out_waits_for_grindr_only_up_to_the_prompt_limit_and_drops_the_rest(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.0.grindr.0.set_delay(Duration::from_secs(60));
	device.0.script.answer_unenroll(Ok(()));
	let started = tokio::time::Instant::now();
	released(&device, Some(PROFILE)).await;
	assert_eq!(started.elapsed(), TOKEN_WAIT);
	let relay = device.relay();
	assert!(!relay.ledger.paired());
	assert_eq!(relay.ledger.orphans(), None);
	assert_eq!(device.0.script.unenrolled(), [helper_record()]);
	assert_eq!(device.0.grindr.0.answered(), 0);
	assert_eq!(
		device
			.0
			.dropped_tokens
			.load(std::sync::atomic::Ordering::SeqCst),
		1
	);
	tokio::time::sleep(Duration::from_secs(41)).await;
	assert_eq!(device.0.grindr.0.answered(), 1);
}

#[tokio::test]
async fn signing_out_while_a_pairing_still_waits_for_its_token_clears_it_too() {
	let device = FakeDevice::new();
	turn_on(&device).await.unwrap();
	released(&device, Some(PROFILE)).await;
	assert!(!device.0.ledgers.lock().unwrap().contains_key(PROFILE));
	assert_eq!(state(&device).await, HelperState::Off);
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
async fn a_relay_pairing_no_helper_ledger_owns_is_forgotten_and_unenrolled() {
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
async fn a_server_that_fails_its_check_on_unenroll_is_never_asked_again() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.0.script.answer_unenroll(Err(PushError::Verification(
		VerificationFailure::KeysMismatch,
	)));
	turn_off(&device).await.unwrap();
	let relay = device.relay();
	assert!(relay.ledger.orphaned_records().is_empty());
	foregrounded(&device).await;
	foregrounded(&device).await;
	assert_eq!(device.0.script.unenrolled(), [helper_record()]);
}

#[tokio::test]
async fn queued_unenrolls_stop_at_the_first_one_that_fails_its_check() {
	for (failure, kept) in [
		(VerificationFailure::KeysBinding, 0),
		(VerificationFailure::DigestNotAllowed, 2),
	] {
		let device = FakeDevice::new();
		let relay = device.relay();
		for p256dh in ["BFirstKey", "BSecondKey"] {
			relay
				.ledger
				.queue_unenroll(&relay_protocol::RelayRecord {
					p256dh: p256dh.to_owned(),
					credential: Credential::AppKey(APP_KEY.to_owned()),
				})
				.unwrap();
		}
		device
			.0
			.script
			.answer_unenroll(Err(PushError::Verification(failure)));
		foregrounded(&device).await;
		assert_eq!(device.0.script.unenrolled().len(), 1, "{failure:?}");
		assert_eq!(relay.ledger.orphaned_records().len(), kept, "{failure:?}");
	}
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
async fn a_session_that_already_ended_is_released_by_the_relay_s_own_profile() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.0.script.answer_unenroll(Ok(()));
	device.sign_in(None);
	released(&device, None).await;
	let relay = device.relay();
	assert_eq!(device.0.script.unenrolled(), [helper_record()]);
	assert!(!relay.ledger.paired());
	assert_eq!(relay.ledger.orphans(), None);
	assert!(relay.ledger.orphaned_records().is_empty());
	assert!(device.0.grindr.0.sent().is_empty());
	assert!(!device.0.ledgers.lock().unwrap().contains_key(PROFILE));
}

#[tokio::test]
async fn an_ended_profile_named_after_another_signed_in_is_released_without_their_session(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.0.script.answer_unenroll(Ok(()));
	device.sign_in(Some(OTHER));
	released(&device, Some(PROFILE)).await;
	assert_eq!(device.0.script.unenrolled(), [helper_record()]);
	assert!(!device.relay().ledger.paired());
	assert!(device.0.grindr.0.sent().is_empty());
}

#[tokio::test]
async fn another_account_s_relay_pairing_is_unenrolled_rather_than_stopped() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.0.script.answer_unenroll(Ok(()));
	device.sign_in(Some(OTHER));
	foregrounded(&device).await;
	let relay = device.relay();
	assert!(!relay.ledger.paired());
	assert_eq!(device.0.script.unenrolled(), [helper_record()]);
	assert_eq!(recorded(&device), None);
	assert!(device.0.grindr.0.sent().is_empty());
	assert!(device.notices().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_sign_out_waits_for_the_flow_lock_only_briefly_and_no_flow_stores_the_ledger_after_it(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.0.script.delay_lookups(Duration::from_secs(30));
	device
		.0
		.script
		.answer_lookup(Ok(Registration::Ready(NEW_TOKEN.to_owned())));
	device.0.script.answer_unenroll(Ok(()));
	let looking_up = tokio::spawn({
		let device = device.clone();
		async move { foregrounded(&device).await }
	});
	tokio::time::sleep(Duration::from_secs(1)).await;
	assert_eq!(device.0.script.looked_up().len(), 1);
	let started = tokio::time::Instant::now();
	released(&device, Some(PROFILE)).await;
	assert_eq!(started.elapsed(), LOCK_WAIT);
	assert_eq!(
		sent_paths(&device),
		["DELETE /v3/push-tokens/fid%3AAPA91bX"]
	);
	device.sign_in(Some(OTHER));
	looking_up.await.unwrap();
	assert!(!device.0.ledgers.lock().unwrap().contains_key(PROFILE));
	assert!(!device.relay().ledger.paired());
	assert_eq!(device.relay().ledger.fcm_token(), None);
}

#[tokio::test(start_paused = true)]
async fn a_token_the_server_answers_after_sign_out_is_never_committed() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	device.awaiting_token();
	device.relay();
	device.0.script.delay_lookups(Duration::from_secs(30));
	device
		.0
		.script
		.answer_lookup(Ok(Registration::Ready(FCM_TOKEN.to_owned())));
	let looking_up = tokio::spawn({
		let device = device.clone();
		async move { foregrounded(&device).await }
	});
	tokio::time::sleep(Duration::from_secs(1)).await;
	assert_eq!(device.0.script.looked_up(), [helper_record()]);
	device.sign_in(Some(OTHER));
	looking_up.await.unwrap();
	let relay = device.relay();
	assert!(!relay.ledger.paired());
	assert!(relay.ledger.orphaned_records().is_empty());
	assert_eq!(relay.ledger.orphans(), None);
	assert!(device.0.grindr.0.sent().is_empty());
}

#[tokio::test]
async fn a_helper_ledger_is_kept_only_for_the_profile_signed_in() {
	let device = FakeDevice::new();
	device.sign_in(Some(OTHER));
	assert!(!kept(&device, PROFILE, &device.ready_pairing()));
	assert!(!device.0.ledgers.lock().unwrap().contains_key(PROFILE));
	device.sign_in(Some(PROFILE));
	assert!(kept(&device, PROFILE, &device.ready_pairing()));
}

#[tokio::test]
async fn a_paired_helper_ledger_whose_relay_pairing_is_gone_shows_as_damaged() {
	let device = FakeDevice::new();
	device
		.0
		.ledgers
		.lock()
		.unwrap()
		.insert(PROFILE.to_owned(), device.ready_pairing());
	assert_eq!(state(&device).await, HelperState::Damaged);
	assert_eq!(view(&device), HelperView::Damaged);
	assert_eq!(device.notices(), [Notice::Damaged]);
	assert_eq!(state(&device).await, HelperState::Damaged);
	assert_eq!(device.notices(), [Notice::Damaged]);
}

#[tokio::test]
async fn a_helper_asked_to_pair_again_keeps_asking_although_its_relay_pairing_is_gone(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.0.script.answer_lookup(Ok(Registration::Rejected));
	foregrounded(&device).await;
	assert!(!device.relay().ledger.paired());
	assert_eq!(state(&device).await, HelperState::PairAgain);
	assert!(device.notices().is_empty());
}

#[tokio::test]
async fn an_aborted_setup_still_waiting_for_its_token_is_not_taken_for_damage()
{
	let device = FakeDevice::new();
	device.awaiting_token();
	*device.0.aborted.lock().unwrap() =
		push_helper_link::SetupId::of_wire(AWAITING_SETUP);
	foregrounded(&device).await;
	assert!(device.notices().is_empty());
	assert_ne!(view(&device), HelperView::Damaged);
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

fn helper_enrollment() -> relay_protocol::Enrollment {
	relay_protocol::Enrollment {
		to: None,
		p256dh: P256DH.to_owned(),
		credential: Credential::AppKey(APP_KEY.to_owned()),
	}
}

fn helper_answering(device: &FakeDevice) -> FakeHelper {
	let opened = device.0.opened.lock().unwrap();
	FakeHelper::taking(opened.last().unwrap()).unwrap()
}

#[tokio::test]
async fn a_paired_answer_commits_the_relay_and_registers_its_token() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	turn_on(&device).await.unwrap();
	let answer = helper_answering(&device)
		.paired(1, &helper_enrollment(), &test_relay_key(), Some(FCM_TOKEN))
		.unwrap();
	receive(&device, &answer).await;
	let relay = device.relay();
	assert!(relay.ledger.paired());
	assert!(relay.ledger.registered().contains(FCM_TOKEN));
	assert_eq!(view(&device), HelperView::Paired);
}

#[tokio::test]
async fn a_paired_answer_waits_until_an_unfinished_stop_settles() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	assert_eq!(turn_on(&device).await.unwrap(), HelperState::Pairing);
	let answer = helper_answering(&device)
		.paired(1, &helper_enrollment(), &test_relay_key(), Some(NEW_TOKEN))
		.unwrap();
	let relay = device.relay();
	relay.ledger.begin_stop(Stop::Unverified).unwrap();
	device.0.shelf.refuse_edits_of(Some("stop"));
	receive(&device, &answer).await;
	device.0.shelf.refuse_edits_of(None);
	assert!(relay.kill_switch.unfinished());
	assert_eq!(relay.ledger.fcm_token().as_deref(), Some(FCM_TOKEN));
}

#[tokio::test(start_paused = true)]
async fn a_commit_answered_while_the_account_is_being_released_never_lands() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	device.paired(Some(FCM_TOKEN));
	device.relay().ledger.forget(None).unwrap();
	device.awaiting_token();
	device.0.grindr.0.set_delay(Duration::from_secs(15));
	device.0.script.delay_lookups(Duration::from_secs(7));
	device
		.0
		.script
		.answer_lookup(Ok(Registration::Ready(NEW_TOKEN.to_owned())));
	device.0.script.answer_unenroll(Ok(()));
	let looking_up = tokio::spawn({
		let device = device.clone();
		async move { foregrounded(&device).await }
	});
	tokio::time::sleep(Duration::from_secs(1)).await;
	released(&device, Some(PROFILE)).await;
	looking_up.await.unwrap();
	let relay = device.relay();
	assert!(!relay.ledger.paired());
	assert!(!device.0.ledgers.lock().unwrap().contains_key(PROFILE));
	assert!(!device.home().is_releasing(PROFILE));
	assert_eq!(
		sent_paths(&device),
		["DELETE /v3/push-tokens/fid%3AAPA91bX"]
	);
}

#[tokio::test]
async fn an_unenroll_refused_for_an_old_digest_list_waits_for_the_next_lookup_time(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	let relay = device.relay();
	relay
		.ledger
		.queue_unenroll(&relay_protocol::RelayRecord {
			p256dh: "BQueuedKey".to_owned(),
			credential: Credential::AppKey(APP_KEY.to_owned()),
		})
		.unwrap();
	device.0.script.answer_unenroll(Err(PushError::Verification(
		VerificationFailure::DigestNotAllowed,
	)));
	foregrounded(&device).await;
	foregrounded(&device).await;
	assert_eq!(device.0.script.unenrolled().len(), 1);
	assert_eq!(relay.ledger.orphaned_records().len(), 1);
	device.0.now.store(
		NOW + push_helper_link::LOOKUP_INTERVAL_SECONDS,
		std::sync::atomic::Ordering::SeqCst,
	);
	device.0.script.answer_unenroll(Ok(()));
	foregrounded(&device).await;
	assert_eq!(device.0.script.unenrolled().len(), 2);
	assert!(relay.ledger.orphaned_records().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_commit_answered_after_the_release_but_before_sign_out_never_lands() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	device.awaiting_token();
	device.relay();
	device.0.script.delay_lookups(Duration::from_secs(10));
	device
		.0
		.script
		.answer_lookup(Ok(Registration::Ready(NEW_TOKEN.to_owned())));
	device.0.script.answer_unenroll(Ok(()));
	let looking_up = tokio::spawn({
		let device = device.clone();
		async move { foregrounded(&device).await }
	});
	tokio::time::sleep(Duration::from_secs(1)).await;
	let releasing = released(&device, Some(PROFILE)).await;
	assert!(releasing.is_some());
	assert!(device.home().is_releasing(PROFILE));
	tokio::time::sleep(Duration::from_secs(10)).await;
	looking_up.await.unwrap();
	assert!(!device.relay().ledger.paired());
	assert!(!device.0.ledgers.lock().unwrap().contains_key(PROFILE));
	drop(releasing);
	assert!(!device.home().is_releasing(PROFILE));
	device.sign_in(None);
	assert!(device.0.grindr.0.sent().is_empty());
}

const RENEWED_P256DH: &str =
	"BGD-1LolWp0xyWHrdMY1bWjASbiSO2H6bOZpYi5g8p-2eQP-EAi4vJmkGunpVii8ZPLxsgwtfp9Rd6PClNRGIpk";
const RENEWED_APP_KEY: &str = "EBESExQVFhcYGRobHB0eHw";

fn renewed_enrollment() -> relay_protocol::Enrollment {
	relay_protocol::Enrollment {
		to: None,
		p256dh: RENEWED_P256DH.to_owned(),
		credential: Credential::AppKey(RENEWED_APP_KEY.to_owned()),
	}
}

fn renewed_record() -> Record {
	Record {
		p256dh: RENEWED_P256DH.to_owned(),
		credential: Credential::AppKey(RENEWED_APP_KEY.to_owned()),
	}
}

fn a_lookup_later(device: &FakeDevice) {
	device.0.now.fetch_add(
		push_helper_link::LOOKUP_INTERVAL_SECONDS,
		std::sync::atomic::Ordering::SeqCst,
	);
}

async fn renewed_after_a_server_restart(
	device: &FakeDevice,
	renewed_token: Option<&str>,
) {
	turn_on(device).await.unwrap();
	let helper = helper_answering(device);
	let paired = helper
		.paired(1, &helper_enrollment(), &test_relay_key(), Some(FCM_TOKEN))
		.unwrap();
	receive(device, &paired).await;
	a_lookup_later(device);
	device.0.script.answer_lookup(Err(PushError::Gone));
	foregrounded(device).await;
	assert_eq!(device.0.script.looked_up(), [helper_record()]);
	assert_eq!(device.0.opened.lock().unwrap().len(), 2);
	let renewed = helper
		.paired(2, &renewed_enrollment(), &test_relay_key(), renewed_token)
		.unwrap();
	receive(device, &renewed).await;
	assert_eq!(view(device), HelperView::Paired);
}

async fn signing_out_after_a_renewal_unenrolls_the_renewed_enrollment(
	renewed_token: Option<&str>,
) {
	let device = FakeDevice::new();
	renewed_after_a_server_restart(&device, renewed_token).await;
	device.0.script.answer_unenroll(Ok(()));
	device.0.script.answer_unenroll(Ok(()));
	released(&device, None).await;
	let relay = device.relay();
	assert!(device.0.script.unenrolled().contains(&renewed_record()));
	assert!(!relay.ledger.paired());
	assert!(relay.ledger.orphaned_records().is_empty());
	assert!(!device.0.ledgers.lock().unwrap().contains_key(PROFILE));
}

#[tokio::test]
async fn signing_out_after_a_renewal_with_a_token_unenrolls_the_renewed_enrollment(
) {
	let _lane = alone_in_the_grindr_lane().await;
	signing_out_after_a_renewal_unenrolls_the_renewed_enrollment(Some(
		NEW_TOKEN,
	))
	.await;
}

#[tokio::test]
async fn signing_out_after_a_renewal_still_registering_unenrolls_the_renewed_enrollment(
) {
	let _lane = alone_in_the_grindr_lane().await;
	signing_out_after_a_renewal_unenrolls_the_renewed_enrollment(None).await;
}

async fn a_lookup_after_a_renewal_asks_for_the_renewed_enrollment(
	renewed_token: Option<&str>,
) {
	let device = FakeDevice::new();
	renewed_after_a_server_restart(&device, renewed_token).await;
	a_lookup_later(&device);
	device
		.0
		.script
		.answer_lookup(Ok(Registration::Ready(NEW_TOKEN.to_owned())));
	foregrounded(&device).await;
	assert_eq!(
		device.0.script.looked_up(),
		[helper_record(), renewed_record()]
	);
	assert_eq!(
		device.relay().ledger.enrollment(),
		Some(renewed_enrollment())
	);
}

#[tokio::test]
async fn a_lookup_after_a_renewal_with_a_token_asks_for_the_renewed_enrollment()
{
	let _lane = alone_in_the_grindr_lane().await;
	a_lookup_after_a_renewal_asks_for_the_renewed_enrollment(Some(NEW_TOKEN))
		.await;
}

#[tokio::test]
async fn a_lookup_after_a_renewal_still_registering_asks_for_the_renewed_enrollment(
) {
	let _lane = alone_in_the_grindr_lane().await;
	a_lookup_after_a_renewal_asks_for_the_renewed_enrollment(None).await;
}

fn renewed_relay_record() -> relay_protocol::RelayRecord {
	renewed_enrollment().record()
}

fn renewed_unenrolls(device: &FakeDevice) -> usize {
	device
		.0
		.script
		.unenrolled()
		.iter()
		.filter(|record| **record == renewed_record())
		.count()
}

async fn a_renewed_enrollment_left_by_a_failed_sign_out_is_unenrolled_later(
	renewed_token: Option<&str>,
) {
	let device = FakeDevice::new();
	renewed_after_a_server_restart(&device, renewed_token).await;
	let script = &device.0.script;
	script.answer_unenroll_of(P256DH, Err(PushError::Gone));
	script.answer_unenroll_of(
		RENEWED_P256DH,
		Err(PushError::Transient(Transient::Network)),
	);
	released(&device, None).await;
	device.sign_in(None);
	let relay = device.relay();
	assert_eq!(script.unenrolled().first(), Some(&renewed_record()));
	assert_eq!(renewed_unenrolls(&device), 1);
	assert!(!relay.ledger.paired());
	assert_eq!(
		relay.ledger.orphaned_records(),
		[renewed_relay_record()].into()
	);
	script.answer_unenroll_of(RENEWED_P256DH, Ok(()));
	foregrounded(&device).await;
	assert_eq!(renewed_unenrolls(&device), 2);
	assert!(relay.ledger.orphaned_records().is_empty());
}

#[tokio::test]
async fn a_renewal_still_registering_left_by_a_failed_sign_out_is_unenrolled_later(
) {
	let _lane = alone_in_the_grindr_lane().await;
	a_renewed_enrollment_left_by_a_failed_sign_out_is_unenrolled_later(None)
		.await;
}

#[tokio::test]
async fn a_renewal_with_a_token_left_by_a_failed_sign_out_is_unenrolled_later()
{
	let _lane = alone_in_the_grindr_lane().await;
	a_renewed_enrollment_left_by_a_failed_sign_out_is_unenrolled_later(Some(
		NEW_TOKEN,
	))
	.await;
}

#[tokio::test]
async fn a_renewal_still_registering_left_by_a_failed_turn_off_is_unenrolled_later(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	renewed_after_a_server_restart(&device, None).await;
	let script = &device.0.script;
	script.answer_unenroll_of(P256DH, Err(PushError::Gone));
	script.answer_unenroll_of(
		RENEWED_P256DH,
		Err(PushError::Transient(Transient::Network)),
	);
	turn_off(&device).await.unwrap();
	let relay = device.relay();
	assert_eq!(renewed_unenrolls(&device), 1);
	assert!(relay
		.ledger
		.orphaned_records()
		.contains(&renewed_relay_record()));
	script.answer_unenroll_of(RENEWED_P256DH, Ok(()));
	foregrounded(&device).await;
	assert_eq!(renewed_unenrolls(&device), 2);
	assert!(relay.ledger.orphaned_records().is_empty());
}

fn failed_check(failure: VerificationFailure) -> Result<(), PushError> {
	Err(PushError::Verification(failure))
}

fn both_relay_records(
) -> std::collections::BTreeSet<relay_protocol::RelayRecord> {
	[renewed_relay_record(), helper_enrollment().record()].into()
}

async fn later_unenrolls_as_an_updated_build(
	device: &FakeDevice,
) -> Vec<Record> {
	let before = device.0.script.unenrolled().len();
	device.sign_in(None);
	a_lookup_later(device);
	device.0.script.answer_unenroll(Ok(()));
	device.0.script.answer_unenroll(Ok(()));
	foregrounded(device).await;
	device.0.script.unenrolled().split_off(before)
}

#[tokio::test]
async fn a_sign_out_whose_awaiting_unenroll_is_unverified_asks_that_server_nothing_more(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	renewed_after_a_server_restart(&device, None).await;
	device.0.script.answer_unenroll_of(
		RENEWED_P256DH,
		failed_check(VerificationFailure::KeysMismatch),
	);
	released(&device, None).await;
	let relay = device.relay();
	assert_eq!(device.0.script.unenrolled(), [renewed_record()]);
	assert!(!relay.ledger.paired());
	assert!(relay.ledger.orphaned_records().is_empty());
	assert_eq!(later_unenrolls_as_an_updated_build(&device).await, []);
}

#[tokio::test]
async fn a_sign_out_whose_committed_unenroll_is_unverified_asks_that_server_nothing_more(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	renewed_after_a_server_restart(&device, None).await;
	let script = &device.0.script;
	script.answer_unenroll_of(
		RENEWED_P256DH,
		Err(PushError::Transient(Transient::Network)),
	);
	script.answer_unenroll_of(
		P256DH,
		failed_check(VerificationFailure::KeysBinding),
	);
	released(&device, None).await;
	let relay = device.relay();
	assert_eq!(script.unenrolled(), [renewed_record(), helper_record()]);
	assert!(!relay.ledger.paired());
	assert!(relay.ledger.orphaned_records().is_empty());
	assert_eq!(later_unenrolls_as_an_updated_build(&device).await, []);
}

#[tokio::test]
async fn a_sign_out_whose_awaiting_unenroll_is_outdated_keeps_both_for_an_updated_build(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	renewed_after_a_server_restart(&device, None).await;
	device.0.script.answer_unenroll_of(
		RENEWED_P256DH,
		failed_check(VerificationFailure::DigestNotAllowed),
	);
	released(&device, None).await;
	let relay = device.relay();
	assert_eq!(device.0.script.unenrolled(), [renewed_record()]);
	assert!(!relay.ledger.paired());
	assert_eq!(relay.ledger.orphaned_records(), both_relay_records());
	let later = later_unenrolls_as_an_updated_build(&device).await;
	assert_eq!(later.len(), 2);
	assert!(later.contains(&renewed_record()));
	assert!(later.contains(&helper_record()));
	assert!(relay.ledger.orphaned_records().is_empty());
}

#[tokio::test]
async fn a_sign_out_whose_second_unenroll_is_outdated_keeps_both_for_an_updated_build(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	renewed_after_a_server_restart(&device, None).await;
	let script = &device.0.script;
	script.answer_unenroll_of(
		RENEWED_P256DH,
		Err(PushError::Transient(Transient::Network)),
	);
	script.answer_unenroll_of(
		P256DH,
		failed_check(VerificationFailure::DigestNotAllowed),
	);
	released(&device, None).await;
	let relay = device.relay();
	assert_eq!(script.unenrolled(), [renewed_record(), helper_record()]);
	assert!(!relay.ledger.paired());
	assert_eq!(relay.ledger.orphaned_records(), both_relay_records());
}

#[tokio::test]
async fn a_sign_out_before_any_pairing_committed_bars_an_unverified_unenroll() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	device.awaiting_token();
	device
		.0
		.script
		.answer_unenroll(failed_check(VerificationFailure::KeysMismatch));
	released(&device, Some(PROFILE)).await;
	let relay = device.relay();
	assert_eq!(device.0.script.unenrolled(), [helper_record()]);
	assert!(relay.ledger.orphaned_records().is_empty());
	assert_eq!(later_unenrolls_as_an_updated_build(&device).await, []);
}

#[tokio::test]
async fn a_sign_out_before_any_pairing_committed_keeps_an_outdated_unenroll() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	device.awaiting_token();
	device
		.0
		.script
		.answer_unenroll(failed_check(VerificationFailure::DigestNotAllowed));
	released(&device, Some(PROFILE)).await;
	let relay = device.relay();
	assert_eq!(device.0.script.unenrolled(), [helper_record()]);
	assert_eq!(relay.ledger.orphaned_records().len(), 1);
	assert_eq!(
		later_unenrolls_as_an_updated_build(&device).await,
		[helper_record()]
	);
}

async fn renewed_with_an_outdated_unenroll() -> FakeDevice {
	let device = FakeDevice::new();
	renewed_after_a_server_restart(&device, Some(NEW_TOKEN)).await;
	device.0.script.answer_unenroll_of(
		RENEWED_P256DH,
		failed_check(VerificationFailure::DigestNotAllowed),
	);
	device
}

#[tokio::test]
async fn a_sign_out_whose_only_unenroll_is_outdated_keeps_it_for_an_updated_build(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = renewed_with_an_outdated_unenroll().await;
	released(&device, None).await;
	let relay = device.relay();
	assert_eq!(device.0.script.unenrolled(), [renewed_record()]);
	assert!(!relay.ledger.paired());
	assert_eq!(
		relay.ledger.orphaned_records(),
		[renewed_relay_record()].into()
	);
	assert_eq!(
		later_unenrolls_as_an_updated_build(&device).await,
		[renewed_record()]
	);
	assert!(relay.ledger.orphaned_records().is_empty());
}

#[tokio::test]
async fn a_sign_out_whose_outdated_stop_cannot_settle_sends_its_queue_only_once_it_does(
) {
	let _lane = alone_in_the_grindr_lane().await;
	for stuck in ["stop", "unfinished_stop"] {
		let device = FakeDevice::new();
		renewed_after_a_server_restart(&device, None).await;
		device.0.script.answer_unenroll_of(
			RENEWED_P256DH,
			failed_check(VerificationFailure::DigestNotAllowed),
		);
		device.0.shelf.refuse_edits_of(Some(stuck));
		released(&device, None).await;
		let relay = device.relay();
		assert!(relay.kill_switch.unfinished(), "{stuck}");
		assert_eq!(
			relay.ledger.orphaned_records(),
			both_relay_records(),
			"{stuck}"
		);
		device.sign_in(None);
		a_lookup_later(&device);
		device.0.script.answer_unenroll(Ok(()));
		device.0.script.answer_unenroll(Ok(()));
		foregrounded(&device).await;
		assert!(relay.kill_switch.unfinished(), "{stuck}");
		assert_eq!(device.0.script.unenrolled(), [renewed_record()], "{stuck}");
		assert_eq!(
			relay.ledger.orphaned_records(),
			both_relay_records(),
			"{stuck}"
		);
		device.0.shelf.refuse_edits_of(None);
		foregrounded(&device).await;
		assert!(!relay.kill_switch.unfinished(), "{stuck}");
		assert!(!relay.ledger.paired(), "{stuck}");
		foregrounded(&device).await;
		let unenrolled = device.0.script.unenrolled();
		assert_eq!(unenrolled.len(), 3, "{stuck}");
		assert!(unenrolled[1..].contains(&renewed_record()), "{stuck}");
		assert!(unenrolled[1..].contains(&helper_record()), "{stuck}");
		assert!(relay.ledger.orphaned_records().is_empty(), "{stuck}");
	}
}

#[tokio::test]
async fn a_sign_out_whose_only_unenroll_is_unverified_leaves_nothing_queued() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	renewed_after_a_server_restart(&device, Some(NEW_TOKEN)).await;
	device.0.script.answer_unenroll_of(
		RENEWED_P256DH,
		failed_check(VerificationFailure::KeysMismatch),
	);
	released(&device, None).await;
	let relay = device.relay();
	assert_eq!(device.0.script.unenrolled(), [renewed_record()]);
	assert!(!relay.ledger.paired());
	assert!(relay.ledger.orphaned_records().is_empty());
	assert_eq!(later_unenrolls_as_an_updated_build(&device).await, []);
}

#[tokio::test]
async fn dropping_a_signed_out_account_s_tokens_keeps_its_outdated_unenroll() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = renewed_with_an_outdated_unenroll().await;
	device.0.grindr.0.set_status(500);
	released(&device, None).await;
	let relay = device.relay();
	assert_eq!(relay.ledger.orphans(), None);
	assert!(
		device
			.0
			.dropped_tokens
			.load(std::sync::atomic::Ordering::SeqCst)
			> 0
	);
	assert_eq!(
		relay.ledger.orphaned_records(),
		[renewed_relay_record()].into()
	);
}

#[tokio::test(start_paused = true)]
async fn a_sign_out_killed_before_its_answer_leaves_the_live_pairing_unqueued()
{
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	renewed_after_a_server_restart(&device, Some(NEW_TOKEN)).await;
	device.0.script.delay_unenrolls(Duration::from_secs(10));
	let signing_out = tokio::spawn({
		let device = device.clone();
		async move {
			released(&device, None).await;
		}
	});
	tokio::time::sleep(Duration::from_secs(5)).await;
	assert_eq!(device.0.script.unenrolled(), [renewed_record()]);
	signing_out.abort();
	assert!(signing_out.await.unwrap_err().is_cancelled());
	let relay = device.relay();
	assert!(relay.ledger.paired());
	assert!(relay.ledger.orphaned_records().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_release_ends_by_the_deadline_it_was_given_whatever_holds_it_up() {
	let _lane = alone_in_the_grindr_lane().await;
	for given in [0, 3, 8] {
		let given = Duration::from_secs(given);
		let device = FakeDevice::new();
		paired_and_registered(&device);
		device.0.grindr.0.set_delay(Duration::from_secs(60));
		device.0.script.delay_unenrolls(Duration::from_secs(60));
		let _busy = device.home().flow.lock().await;
		let started = Instant::now();
		released_by(&device, Some(PROFILE), started + given).await;
		assert_eq!(started.elapsed(), given);
		let relay = device.relay();
		assert!(!relay.ledger.paired());
		assert!(!device.0.ledgers.lock().unwrap().contains_key(PROFILE));
	}
}

#[tokio::test(start_paused = true)]
async fn a_sign_in_over_a_hidden_session_takes_twenty_seconds_at_most() {
	use crate::api::auth::hidden_account::{
		end_hidden_session, hidden_account_released, HiddenAccountRequests,
	};
	use tauri::{Listener, Manager};
	let _lane = alone_in_the_grindr_lane().await;
	for (answers_after, takes) in [(Some(0), 15), (Some(12), 20), (None, 20)] {
		let app = tauri::test::mock_builder()
			.manage(HiddenAccountRequests::default())
			.build(tauri::test::mock_context(tauri::test::noop_assets()))
			.unwrap();
		if let Some(after) = answers_after {
			let handle = app.handle().clone();
			app.listen("auth:release-hidden-account", move |event| {
				let request: serde_json::Value =
					serde_json::from_str(event.payload()).unwrap();
				let id = request["id"].as_u64().unwrap();
				let handle = handle.clone();
				tokio::spawn(async move {
					tokio::time::sleep(Duration::from_secs(after)).await;
					hidden_account_released(handle.state(), id);
				});
			});
		}
		let client = grindr::GrindrClient::new(
			grindr::DeviceInfo::generate(),
			Some(grindr::Session {
				credentials: grindr::Credentials {
					email: "user@example.com".to_owned(),
					profile_id: Some(PROFILE.to_owned()),
					auth_token: "auth-token".to_owned(),
					kind: grindr::SessionKind::Email,
					third_party_user_id: None,
				},
				token: None,
			}),
		)
		.unwrap();
		let device = FakeDevice::new();
		paired_and_registered(&device);
		device.0.grindr.0.set_delay(Duration::from_secs(60));
		device.0.script.delay_unenrolls(Duration::from_secs(60));
		let _busy = device.home().flow.lock().await;
		let started = Instant::now();
		end_hidden_session(app.handle(), &client, |deadline| {
			let device = device.clone();
			async move {
				released_by(&device, None, deadline).await;
				assert_eq!(
					started.elapsed(),
					Duration::from_secs(15),
					"{answers_after:?}"
				);
				Ok(())
			}
		})
		.await
		.unwrap();
		assert_eq!(
			started.elapsed(),
			Duration::from_secs(takes),
			"{answers_after:?}"
		);
	}
}

#[tokio::test]
async fn a_release_naming_an_account_leaves_another_account_s_pairing_alone() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	another_account_awaits_beside_a_live_pairing(&device).await;
	device.sign_in(Some(PROFILE));
	device.0.script.answer_unenroll_of(RENEWED_P256DH, Ok(()));
	let sent = device.0.grindr.0.sent().len();
	let releasing = released(&device, Some(OTHER)).await;
	let relay = device.relay();
	assert!(relay.ledger.paired());
	assert_eq!(relay.ledger.profile_id().as_deref(), Some(PROFILE));
	assert_eq!(device.0.script.unenrolled(), [renewed_record()]);
	assert!(relay.ledger.orphaned_records().is_empty());
	assert!(device.0.ledgers.lock().unwrap().contains_key(PROFILE));
	assert!(!device.0.ledgers.lock().unwrap().contains_key(OTHER));
	assert_eq!(device.0.grindr.0.sent().len(), sent);
	assert!(!device.home().is_releasing(PROFILE));
	drop(releasing);
}

async fn another_account_awaits_beside_a_live_pairing(device: &FakeDevice) {
	renewed_after_a_server_restart(device, None).await;
	{
		let mut ledgers = device.0.ledgers.lock().unwrap();
		let awaiting = ledgers.remove(PROFILE).unwrap();
		ledgers.insert(OTHER.to_owned(), awaiting);
	}
	device.paired(Some(FCM_TOKEN));
	device.sign_in(None);
	assert!(device.relay().ledger.paired());
}

fn nothing_of_either_account_is_left(device: &FakeDevice) {
	let relay = device.relay();
	assert!(!relay.ledger.paired());
	assert_eq!(relay.ledger.orphans(), None);
	let ledgers = device.0.ledgers.lock().unwrap();
	assert!(!ledgers.contains_key(PROFILE));
	assert!(!ledgers.contains_key(OTHER));
}

#[tokio::test]
async fn a_release_with_nobody_signed_in_frees_the_pairing_of_the_account_it_names(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.sign_in(None);
	device.0.script.answer_unenroll(Ok(()));
	released(&device, Some(PROFILE)).await;
	assert_eq!(device.0.script.unenrolled(), [helper_record()]);
	assert!(device.relay().ledger.orphaned_records().is_empty());
	nothing_of_either_account_is_left(&device);
}

#[tokio::test]
async fn a_release_with_nobody_signed_in_frees_both_the_named_account_and_the_pairing(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	another_account_awaits_beside_a_live_pairing(&device).await;
	device.0.script.answer_unenroll(Ok(()));
	device.0.script.answer_unenroll(Ok(()));
	let releasing = released(&device, Some(OTHER)).await;
	assert!(device.home().is_releasing(PROFILE));
	assert!(device.home().is_releasing(OTHER));
	assert_eq!(
		device.0.script.unenrolled(),
		[renewed_record(), helper_record()]
	);
	assert!(device.relay().ledger.orphaned_records().is_empty());
	nothing_of_either_account_is_left(&device);
	drop(releasing);
	assert!(!device.home().is_releasing(PROFILE));
	assert!(!device.home().is_releasing(OTHER));
}

#[tokio::test(start_paused = true)]
async fn releasing_two_accounts_shares_one_deadline_and_loses_neither_record() {
	let _lane = alone_in_the_grindr_lane().await;
	for given in [0, 3, 8] {
		let given = Duration::from_secs(given);
		let device = FakeDevice::new();
		another_account_awaits_beside_a_live_pairing(&device).await;
		device.0.script.delay_unenrolls(Duration::from_secs(60));
		let started = Instant::now();
		released_by(&device, Some(OTHER), started + given).await;
		assert_eq!(started.elapsed(), given);
		assert_eq!(
			device.relay().ledger.orphaned_records(),
			both_relay_records()
		);
		nothing_of_either_account_is_left(&device);
	}
}

#[tokio::test]
async fn releasing_two_accounts_stops_at_a_failed_check_of_the_first() {
	let _lane = alone_in_the_grindr_lane().await;
	for (failure, kept) in [
		(VerificationFailure::KeysMismatch, 0),
		(VerificationFailure::DigestNotAllowed, 2),
	] {
		let device = FakeDevice::new();
		another_account_awaits_beside_a_live_pairing(&device).await;
		device
			.0
			.script
			.answer_unenroll_of(RENEWED_P256DH, failed_check(failure));
		released(&device, Some(OTHER)).await;
		assert_eq!(device.0.script.unenrolled(), [renewed_record()]);
		assert_eq!(device.relay().ledger.orphaned_records().len(), kept);
		nothing_of_either_account_is_left(&device);
	}
}

#[tokio::test]
async fn a_stale_account_name_with_nobody_signed_in_still_frees_the_live_pairing(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.sign_in(None);
	device.0.script.answer_unenroll(Ok(()));
	released(&device, Some("999")).await;
	assert_eq!(device.0.script.unenrolled(), [helper_record()]);
	assert!(device.relay().ledger.orphaned_records().is_empty());
	nothing_of_either_account_is_left(&device);
}

const HOUR: i64 = 60 * 60;
const DAY: i64 = 24 * HOUR;

fn links_opened(device: &FakeDevice) -> usize {
	device.0.opened.lock().unwrap().len()
}

async fn gone_at(device: &FakeDevice, now: i64) -> usize {
	let before = links_opened(device);
	device.0.now.store(now, Ordering::SeqCst);
	device.0.script.answer_lookup(Err(PushError::Gone));
	foregrounded(device).await;
	links_opened(device) - before
}

async fn renewing_since(device: &FakeDevice) -> (FakeHelper, i64) {
	turn_on(device).await.unwrap();
	let helper = helper_answering(device);
	let paired = helper
		.paired(1, &helper_enrollment(), &test_relay_key(), Some(FCM_TOKEN))
		.unwrap();
	receive(device, &paired).await;
	let since = NOW + LOOKUP_INTERVAL_SECONDS;
	assert_eq!(gone_at(device, since).await, 1);
	(helper, since)
}

#[tokio::test]
async fn a_renewal_that_is_not_due_yet_does_not_open_the_helper() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	let (helper, since) = renewing_since(&device).await;
	receive(&device, &helper.later(2, Some(HOUR)).unwrap()).await;
	for check in 1..4 {
		let now = since + check * LOOKUP_INTERVAL_SECONDS;
		assert_eq!(gone_at(&device, now).await, 0, "{check}");
		assert_eq!(view(&device), HelperView::Paired, "{check}");
	}
	assert_eq!(gone_at(&device, since + HOUR).await, 1);
	assert_eq!(device.0.script.looked_up().len(), 5);
}

#[tokio::test]
async fn a_week_of_later_answers_never_asks_to_pair_again() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	let (helper, since) = renewing_since(&device).await;
	let mut tries = 1;
	receive(&device, &helper.later(1 + tries, Some(60)).unwrap()).await;
	for check in 1..7 * 24 * 4 {
		let now = since + check * LOOKUP_INTERVAL_SECONDS;
		if gone_at(&device, now).await > 0 {
			tries += 1;
			let answer = helper.later(1 + tries, Some(60)).unwrap();
			receive(&device, &answer).await;
		}
		assert_eq!(view(&device), HelperView::Paired, "{check}");
	}
	assert!((42..=46).contains(&tries), "{tries}");
	assert!(device.relay().ledger.paired());
	assert!(device.notices().is_empty());
	let renewed = helper
		.paired(
			2 + tries,
			&renewed_enrollment(),
			&test_relay_key(),
			Some(NEW_TOKEN),
		)
		.unwrap();
	receive(&device, &renewed).await;
	assert_eq!(
		device.relay().ledger.enrollment(),
		Some(renewed_enrollment())
	);
}

#[tokio::test]
async fn a_helper_that_never_answers_asks_to_pair_again_after_a_day() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	let (_, since) = renewing_since(&device).await;
	assert_eq!(gone_at(&device, since + 23 * HOUR).await, 1);
	assert_eq!(view(&device), HelperView::Paired);
	assert_eq!(gone_at(&device, since + DAY).await, 0);
	assert_eq!(view(&device), HelperView::PairAgain);
	assert_eq!(device.last_published(), Some(HelperState::PairAgain));
	assert!(device.relay().ledger.paired());
}

#[tokio::test]
async fn a_later_answer_after_turning_off_does_nothing() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	let (helper, _) = renewing_since(&device).await;
	device.0.script.answer_unenroll(Ok(()));
	assert_eq!(turn_off(&device).await.unwrap(), HelperState::Off);
	let before = (device.ledger(), links_opened(&device));
	receive(&device, &helper.later(2, None).unwrap()).await;
	assert_eq!((device.ledger(), links_opened(&device)), before);
	assert_eq!(view(&device), HelperView::Off);
	assert!(!device.relay().ledger.paired());
}

#[tokio::test]
async fn a_later_answer_after_signing_out_does_nothing() {
	let _lane = alone_in_the_grindr_lane().await;
	for next in [None, Some(OTHER), Some(PROFILE)] {
		let device = FakeDevice::new();
		let (helper, _) = renewing_since(&device).await;
		device.0.script.answer_unenroll(Ok(()));
		released(&device, Some(PROFILE)).await;
		device.sign_in(next);
		let opened = links_opened(&device);
		receive(&device, &helper.later(2, None).unwrap()).await;
		assert!(device.0.ledgers.lock().unwrap().is_empty(), "{next:?}");
		assert!(!device.relay().ledger.paired(), "{next:?}");
		assert_eq!(links_opened(&device), opened, "{next:?}");
	}
}

#[tokio::test]
async fn a_later_answer_never_revives_a_helper_the_kill_switch_stopped() {
	let _lane = alone_in_the_grindr_lane().await;
	for (failure, stopped) in [
		(VerificationFailure::KeysBinding, HelperView::Stopped),
		(VerificationFailure::DigestNotAllowed, HelperView::Outdated),
	] {
		let device = FakeDevice::new();
		let (helper, since) = renewing_since(&device).await;
		device
			.0
			.now
			.store(since + LOOKUP_INTERVAL_SECONDS, Ordering::SeqCst);
		device
			.0
			.script
			.answer_lookup(Err(PushError::Verification(failure)));
		foregrounded(&device).await;
		assert_eq!(view(&device), stopped, "{failure:?}");
		let before = (device.ledger(), device.notices());
		receive(&device, &helper.later(2, None).unwrap()).await;
		assert_eq!((device.ledger(), device.notices()), before, "{failure:?}");
		assert!(!device.relay().ledger.paired(), "{failure:?}");
	}
}

#[tokio::test]
async fn a_later_answer_of_another_helper_or_an_older_one_changes_nothing() {
	let _lane = alone_in_the_grindr_lane().await;
	let other = FakeDevice::new();
	let (stranger, _) = renewing_since(&other).await;
	let device = FakeDevice::new();
	let (helper, _) = renewing_since(&device).await;
	let before = device.ledger();
	receive(&device, &stranger.later(2, None).unwrap()).await;
	receive(&device, &helper.later(1, None).unwrap()).await;
	assert_eq!(device.ledger(), before);
	receive(&device, &helper.later(2, None).unwrap()).await;
	assert_ne!(device.ledger(), before);
}

fn missing(device: &FakeDevice, missing: bool) {
	device.0.installed.store(!missing, Ordering::SeqCst);
}

fn in_front(device: &FakeDevice, in_front: bool) {
	device.0.in_front.store(in_front, Ordering::SeqCst);
}

fn open_attempts(device: &FakeDevice) -> usize {
	device.0.open_attempts.load(Ordering::SeqCst)
}

fn pairing_stored(device: &FakeDevice) -> serde_json::Value {
	let mut stored: serde_json::Value =
		serde_json::from_slice(&device.ledger().to_stored()).unwrap();
	let pairing = stored["pairing"].as_object_mut().unwrap();
	pairing["current"].as_object_mut().unwrap().remove("sent");
	stored["pairing"].take()
}

fn nothing_was_torn_down(device: &FakeDevice) -> bool {
	let relay = device.relay();
	relay.ledger.paired()
		&& relay.ledger.enrollment() == Some(helper_enrollment())
		&& relay.ledger.orphaned_records().is_empty()
		&& relay.ledger.orphans().is_none()
		&& relay.ledger.unfinished_stop().is_none()
		&& recorded(device).is_none()
		&& !relay.kill_switch.unfinished()
		&& device.0.script.unenrolled().is_empty()
		&& device.notices().is_empty()
}

#[tokio::test]
async fn a_helper_that_cannot_be_opened_and_is_not_installed_shows_at_once() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	missing(&device, true);
	let before = pairing_stored(&device);
	assert_eq!(gone_at(&device, NOW).await, 0);
	assert_eq!(open_attempts(&device), 1);
	assert_eq!(device.last_published(), Some(HelperState::Missing));
	assert_eq!(state(&device).await, HelperState::Missing);
	assert_eq!(pairing_stored(&device), before);
	assert!(nothing_was_torn_down(&device));
	assert!(sent_paths(&device).is_empty());
}

#[tokio::test]
async fn a_failed_open_while_open_grind_is_not_in_front_changes_nothing() {
	let _lane = alone_in_the_grindr_lane().await;
	for not_installed in [true, false] {
		let device = FakeDevice::new();
		paired_and_registered(&device);
		missing(&device, not_installed);
		in_front(&device, false);
		let before = pairing_stored(&device);
		assert_eq!(gone_at(&device, NOW).await, 0);
		assert_eq!(open_attempts(&device), 1);
		assert_eq!(device.last_published(), Some(HelperState::Paired));
		assert!(!device.ledger().helper_missing());
		assert_eq!(pairing_stored(&device), before);
		assert!(nothing_was_torn_down(&device));
		in_front(&device, true);
		missing(&device, false);
		let next = NOW + LOOKUP_INTERVAL_SECONDS;
		assert_eq!(gone_at(&device, next).await, 1);
		let again = next + LOOKUP_INTERVAL_SECONDS;
		assert_eq!(gone_at(&device, again).await, 1);
	}
}

#[tokio::test]
async fn failed_opens_count_neither_as_tries_nor_as_unanswered() {
	let _lane = alone_in_the_grindr_lane().await;
	for (not_installed, front, shown) in [
		(true, true, HelperState::Missing),
		(true, false, HelperState::Paired),
		(false, false, HelperState::Paired),
	] {
		let device = FakeDevice::new();
		let (_, since) = renewing_since(&device).await;
		let before = pairing_stored(&device);
		missing(&device, not_installed);
		in_front(&device, front);
		for hours in 1..72 {
			assert_eq!(gone_at(&device, since + hours * HOUR).await, 0);
			assert_eq!(device.last_published(), Some(shown), "{hours}");
			assert_eq!(pairing_stored(&device), before, "{hours}");
		}
		assert_eq!(open_attempts(&device), 2 + 71);
		assert!(nothing_was_torn_down(&device));
		missing(&device, false);
		in_front(&device, true);
		assert_eq!(gone_at(&device, since + 3 * DAY).await, 1);
		assert_eq!(view(&device), HelperView::Paired);
		let second = since + 3 * DAY + 2 * LOOKUP_INTERVAL_SECONDS;
		assert_eq!(gone_at(&device, second).await, 0);
		assert_eq!(view(&device), HelperView::PairAgain);
	}
}

#[tokio::test]
async fn a_missing_helper_that_is_back_is_seen_at_every_check_with_its_renewal_as_it_was(
) {
	let _lane = alone_in_the_grindr_lane().await;
	for check in ["foregrounded", "launched", "state"] {
		let device = FakeDevice::new();
		let (helper, since) = renewing_since(&device).await;
		receive(&device, &helper.later(2, None).unwrap()).await;
		let due = since + LOOKUP_INTERVAL_SECONDS;
		missing(&device, true);
		let before = pairing_stored(&device);
		assert_eq!(gone_at(&device, due).await, 0);
		assert_eq!(device.last_published(), Some(HelperState::Missing));
		for _ in 0..2 {
			foregrounded(&device).await;
			assert_eq!(device.last_published(), Some(HelperState::Missing));
		}
		missing(&device, false);
		match check {
			"foregrounded" => foregrounded(&device).await,
			"launched" => launched(&device).await,
			_ => {
				state(&device).await;
			}
		}
		assert_eq!(
			device.last_published(),
			Some(HelperState::Paired),
			"{check}"
		);
		assert!(!device.ledger().helper_missing(), "{check}");
		assert_eq!(pairing_stored(&device), before, "{check}");
		missing(&device, true);
		assert_eq!(state(&device).await, HelperState::Paired, "{check}");
		missing(&device, false);
		let next = due + LOOKUP_INTERVAL_SECONDS;
		assert_eq!(gone_at(&device, next).await, 1, "{check}");
	}
}

#[tokio::test]
async fn turning_off_works_while_the_helper_is_missing() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	missing(&device, true);
	gone_at(&device, NOW).await;
	assert_eq!(state(&device).await, HelperState::Missing);
	device.0.script.answer_unenroll(Ok(()));
	assert_eq!(turn_off(&device).await.unwrap(), HelperState::NotInstalled);
	assert_eq!(view(&device), HelperView::Off);
	assert!(!device.ledger().helper_missing());
	assert!(!device.relay().ledger.paired());
	assert_eq!(device.0.script.unenrolled(), [helper_record()]);
	assert_eq!(
		sent_paths(&device),
		["DELETE /v3/push-tokens/fid%3AAPA91bX"]
	);
	assert!(device.relay().ledger.orphaned_records().is_empty());
}

async fn asked_to_pair_again(device: &FakeDevice) {
	let (_, since) = renewing_since(device).await;
	gone_at(device, since + 23 * HOUR).await;
	gone_at(device, since + DAY).await;
	assert_eq!(view(device), HelperView::PairAgain);
}

#[tokio::test]
async fn pairing_again_while_the_helper_is_missing_says_so_and_touches_nothing()
{
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	asked_to_pair_again(&device).await;
	let before = (pairing_stored(&device), open_attempts(&device));
	missing(&device, true);
	assert_eq!(state(&device).await, HelperState::PairAgain);
	assert_eq!(turn_on(&device).await.unwrap(), HelperState::Missing);
	assert_eq!((pairing_stored(&device), open_attempts(&device)), before);
	assert!(nothing_was_torn_down(&device));
	foregrounded(&device).await;
	assert_eq!(device.last_published(), Some(HelperState::Missing));
	missing(&device, false);
	assert_eq!(state(&device).await, HelperState::PairAgain);
	assert_eq!(turn_on(&device).await.unwrap(), HelperState::Pairing);
	assert_eq!(open_attempts(&device), before.1 + 1);
}

#[tokio::test]
async fn pairing_again_says_so_when_the_missing_helper_cannot_be_recorded() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	asked_to_pair_again(&device).await;
	missing(&device, true);
	device.0.store_fails.store(true, Ordering::SeqCst);
	assert!(matches!(
		turn_on(&device).await,
		Err(AppError::Push(AppPushError::Failed))
	));
	device.0.store_fails.store(false, Ordering::SeqCst);
	assert_eq!(state(&device).await, HelperState::PairAgain);
}

#[tokio::test]
async fn turning_on_while_off_and_the_helper_is_missing_says_and_notes_nothing()
{
	let _lane = alone_in_the_grindr_lane().await;
	let off = FakeDevice::new();
	missing(&off, true);
	assert_eq!(turn_on(&off).await.unwrap(), HelperState::NotInstalled);
	assert!(off.notices().is_empty());
	assert!(off.0.ledgers.lock().unwrap().is_empty());
	let pairing = FakeDevice::new();
	turn_on(&pairing).await.unwrap();
	missing(&pairing, true);
	let before = pairing.ledger();
	assert_eq!(turn_on(&pairing).await.unwrap(), HelperState::Pairing);
	assert_eq!(pairing.ledger(), before);
	assert!(pairing.notices().is_empty());
	let paired = FakeDevice::new();
	paired_and_registered(&paired);
	missing(&paired, true);
	assert_eq!(turn_on(&paired).await.unwrap(), HelperState::Paired);
	assert!(!paired.ledger().helper_missing());
	assert!(paired.notices().is_empty());
	let signed_out = FakeDevice::new();
	signed_out.sign_in(None);
	missing(&signed_out, true);
	assert_eq!(
		turn_on(&signed_out).await.unwrap(),
		HelperState::NotInstalled
	);
	assert!(signed_out.notices().is_empty());
}

async fn stopped_by(device: &FakeDevice, stop: Stop) -> (HelperState, Notice) {
	paired_and_registered(device);
	match stop {
		Stop::Unverified => {
			device.0.script.answer_lookup(Err(PushError::Verification(
				VerificationFailure::KeysMismatch,
			)));
		}
		Stop::Outdated => {
			device.0.script.answer_lookup(Err(PushError::Verification(
				VerificationFailure::DigestNotAllowed,
			)));
		}
		Stop::Damaged => device.0.shelf.damage(),
	}
	foregrounded(device).await;
	match stop {
		Stop::Unverified => (HelperState::Stopped, Notice::Stopped),
		Stop::Outdated => (HelperState::Outdated, Notice::Outdated),
		Stop::Damaged => (HelperState::Damaged, Notice::Damaged),
	}
}

#[tokio::test]
async fn turning_on_again_without_the_helper_says_so_and_keeps_the_reason() {
	let _lane = alone_in_the_grindr_lane().await;
	for stop in [Stop::Unverified, Stop::Outdated, Stop::Damaged] {
		let device = FakeDevice::new();
		let (shown, notice) = stopped_by(&device, stop).await;
		missing(&device, true);
		let before = (device.ledger(), open_attempts(&device));
		for taps in 1..3 {
			assert_eq!(turn_on(&device).await.unwrap(), shown, "{stop:?}");
			let mut said = vec![notice];
			said.extend([Notice::Missing].repeat(taps));
			assert_eq!(device.notices(), said, "{stop:?}");
		}
		assert_eq!((device.ledger(), open_attempts(&device)), before);
		foregrounded(&device).await;
		assert_eq!(device.last_published(), Some(shown), "{stop:?}");
		assert_eq!(device.notices().len(), 3, "{stop:?}");
		missing(&device, false);
		assert_eq!(turn_on(&device).await.unwrap(), HelperState::Pairing);
		assert_eq!(device.notices().len(), 3, "{stop:?}");
	}
}

#[tokio::test]
async fn turning_on_again_says_so_when_the_helper_goes_missing_as_it_opens() {
	let _lane = alone_in_the_grindr_lane().await;
	for stop in [Stop::Unverified, Stop::Outdated, Stop::Damaged] {
		for front in [true, false] {
			let device = FakeDevice::new();
			let (shown, notice) = stopped_by(&device, stop).await;
			device.0.goes_missing.store(true, Ordering::SeqCst);
			in_front(&device, front);
			assert_eq!(turn_on(&device).await.unwrap(), shown, "{stop:?}");
			let mut said = vec![notice];
			said.extend(front.then_some(Notice::Missing));
			assert_eq!(device.notices(), said, "{stop:?} {front}");
			assert!(!device.ledger().helper_missing(), "{stop:?} {front}");
		}
	}
}

#[tokio::test]
async fn pairing_again_without_the_helper_is_shown_in_the_row_and_not_as_a_toast(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	asked_to_pair_again(&device).await;
	missing(&device, true);
	assert_eq!(turn_on(&device).await.unwrap(), HelperState::Missing);
	assert_eq!(turn_on(&device).await.unwrap(), HelperState::Missing);
	assert!(device.notices().is_empty());
}

#[tokio::test]
async fn a_helper_that_goes_missing_as_its_pair_link_opens_is_shown_only_for_a_pairing(
) {
	let _lane = alone_in_the_grindr_lane().await;
	for (gone, front, first_shown, again_shown) in [
		(true, true, HelperState::NotInstalled, HelperState::Missing),
		(
			true,
			false,
			HelperState::NotInstalled,
			HelperState::PairAgain,
		),
		(false, false, HelperState::Off, HelperState::PairAgain),
	] {
		let first = FakeDevice::new();
		first.0.goes_missing.store(gone, Ordering::SeqCst);
		in_front(&first, front);
		assert_eq!(turn_on(&first).await.unwrap(), first_shown);
		assert_eq!(first.ledger(), HelperLedger::new());
		let again = FakeDevice::new();
		asked_to_pair_again(&again).await;
		again.0.goes_missing.store(gone, Ordering::SeqCst);
		in_front(&again, front);
		assert_eq!(turn_on(&again).await.unwrap(), again_shown);
		assert_eq!(
			again.ledger().helper_missing(),
			again_shown == HelperState::Missing
		);
	}
}

#[tokio::test]
async fn a_stop_is_shown_although_the_helper_is_missing() {
	let _lane = alone_in_the_grindr_lane().await;
	for (failure, shown) in [
		(VerificationFailure::KeysBinding, HelperState::Stopped),
		(VerificationFailure::DigestNotAllowed, HelperState::Outdated),
	] {
		let device = FakeDevice::new();
		paired_and_registered(&device);
		missing(&device, true);
		gone_at(&device, NOW).await;
		assert_eq!(device.last_published(), Some(HelperState::Missing));
		device
			.0
			.now
			.store(NOW + LOOKUP_INTERVAL_SECONDS, Ordering::SeqCst);
		device
			.0
			.script
			.answer_lookup(Err(PushError::Verification(failure)));
		foregrounded(&device).await;
		assert_eq!(device.last_published(), Some(shown));
	}
}

#[tokio::test]
async fn damage_is_found_although_the_helper_is_missing() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	missing(&device, true);
	gone_at(&device, NOW).await;
	assert_eq!(device.last_published(), Some(HelperState::Missing));
	device.0.shelf.damage();
	foregrounded(&device).await;
	assert_eq!(device.last_published(), Some(HelperState::Damaged));
}

#[tokio::test]
async fn signing_out_while_the_helper_is_missing_leaves_none_of_it() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	missing(&device, true);
	gone_at(&device, NOW).await;
	device.0.script.answer_unenroll(Ok(()));
	released(&device, Some(PROFILE)).await;
	assert!(device.0.ledgers.lock().unwrap().is_empty());
	assert_eq!(state(&device).await, HelperState::NotInstalled);
}

#[tokio::test]
async fn an_answered_lookup_leaves_a_missing_helper_shown_until_it_is_back() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	missing(&device, true);
	gone_at(&device, NOW).await;
	device
		.0
		.now
		.store(NOW + LOOKUP_INTERVAL_SECONDS, Ordering::SeqCst);
	device
		.0
		.script
		.answer_lookup(Ok(Registration::Ready(FCM_TOKEN.to_owned())));
	foregrounded(&device).await;
	assert_eq!(device.last_published(), Some(HelperState::Missing));
	missing(&device, false);
	foregrounded(&device).await;
	assert_eq!(device.last_published(), Some(HelperState::Paired));
}

fn declines(device: &FakeDevice, declines: bool) {
	device.0.declines.store(declines, Ordering::SeqCst);
}

#[tokio::test]
async fn a_lookup_after_a_failed_open_while_not_in_front_is_due_in_a_minute() {
	let _lane = alone_in_the_grindr_lane().await;
	for not_installed in [true, false] {
		let device = FakeDevice::new();
		paired_and_registered(&device);
		missing(&device, not_installed);
		in_front(&device, false);
		gone_at(&device, NOW).await;
		missing(&device, false);
		in_front(&device, true);
		assert_eq!(gone_at(&device, NOW + 59).await, 0);
		assert_eq!(open_attempts(&device), 1);
		assert_eq!(gone_at(&device, NOW + 60).await, 1);
		assert_eq!(open_attempts(&device), 2);
	}
}

#[tokio::test]
async fn a_failed_open_in_front_leaves_the_lookup_at_its_usual_time() {
	let _lane = alone_in_the_grindr_lane().await;
	for not_installed in [true, false] {
		let device = FakeDevice::new();
		paired_and_registered(&device);
		missing(&device, not_installed);
		declines(&device, true);
		gone_at(&device, NOW).await;
		gone_at(&device, NOW + 60).await;
		gone_at(&device, NOW + LOOKUP_INTERVAL_SECONDS - 1).await;
		assert_eq!(device.0.script.looked_up().len(), 1);
		gone_at(&device, NOW + LOOKUP_INTERVAL_SECONDS).await;
		assert_eq!(device.0.script.looked_up().len(), 2);
	}
}

#[tokio::test]
async fn ten_declines_in_front_end_four_hours_apart_and_never_lead_to_pair_again(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	declines(&device, true);
	let mut asked = Vec::new();
	for check in 0..7 * 24 * 4 {
		let now = NOW + check * LOOKUP_INTERVAL_SECONDS;
		let before = open_attempts(&device);
		assert_eq!(gone_at(&device, now).await, 0);
		if open_attempts(&device) > before {
			asked.push(now);
		}
		assert_eq!(view(&device), HelperView::Paired, "{check}");
		assert_eq!(device.last_published(), Some(HelperState::Paired));
	}
	let waits: Vec<i64> =
		asked.windows(2).map(|pair| pair[1] - pair[0]).collect();
	let first: Vec<i64> = [15, 30, 60, 120].map(|minutes| minutes * 60).into();
	assert_eq!(waits[..4], first);
	assert!(waits.len() > 10);
	assert!(waits[4..].iter().all(|wait| *wait == 4 * HOUR), "{waits:?}");
	assert!(nothing_was_torn_down(&device));
	assert!(!device.ledger().helper_missing());
	declines(&device, false);
	let next = asked.last().unwrap() + 4 * HOUR;
	assert_eq!(gone_at(&device, next).await, 1);
	assert_eq!(gone_at(&device, next + 4 * HOUR).await, 1);
	assert_eq!(view(&device), HelperView::Paired);
}

async fn opening_two(
	first: Result<(), NotOpened>,
	second: Result<(), NotOpened>,
) -> Result<(), NotOpened> {
	let device = FakeDevice::new();
	let relay = device.relay();
	let effects = HelperLedger::new()
		.turn_on(HelperServer::Official, None, relay.kill_switch)
		.unwrap();
	device.0.openings.lock().unwrap().extend([first, second]);
	let opening = execute(
		&device,
		relay,
		[effects.clone(), effects].concat(),
		&mut Vec::new(),
	)
	.await;
	assert_eq!(open_attempts(&device), 2);
	opening
}

#[tokio::test]
async fn two_links_open_only_if_both_do_and_the_first_failure_is_the_one_reported(
) {
	let failures = [
		NotOpened::NotInFront,
		NotOpened::HelperMissing,
		NotOpened::Declined,
	];
	assert_eq!(opening_two(Ok(()), Ok(())).await, Ok(()));
	for failure in failures {
		assert_eq!(opening_two(Err(failure), Ok(())).await, Err(failure));
		assert_eq!(opening_two(Ok(()), Err(failure)).await, Err(failure));
		for later in failures {
			assert_eq!(
				opening_two(Err(failure), Err(later)).await,
				Err(failure)
			);
		}
	}
}

#[tokio::test]
async fn effects_without_a_link_open_nothing_and_fail_nothing() {
	let device = FakeDevice::new();
	let relay = device.relay();
	missing(&device, true);
	let effects = vec![Effect::StoppedNotice];
	assert_eq!(
		execute(&device, relay, effects, &mut Vec::new()).await,
		Ok(())
	);
	assert_eq!(open_attempts(&device), 0);
}

#[tokio::test]
async fn a_server_without_the_stable_label_pauses_deleting_the_grindr_token_and_a_passing_lookup_resumes(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	paired_and_registered(&device);
	device.0.script.answer_lookup(Err(PushError::Paused));

	foregrounded(&device).await;

	let relay = device.relay();
	assert!(relay.ledger.paused());
	assert!(relay.ledger.paired());
	assert!(!relay.kill_switch.unfinished());
	assert_eq!(view(&device), HelperView::Paired);
	assert!(device.notices().is_empty());
	assert!(device.0.script.unenrolled().is_empty());
	assert_eq!(
		sent_paths(&device),
		["DELETE /v3/push-tokens/fid%3AAPA91bX"]
	);

	device.0.now.fetch_add(
		push_helper_link::LOOKUP_INTERVAL_SECONDS,
		std::sync::atomic::Ordering::SeqCst,
	);
	device
		.0
		.script
		.answer_lookup(Ok(Registration::Ready(FCM_TOKEN.to_owned())));
	foregrounded(&device).await;

	assert!(!relay.ledger.paused());
	assert!(relay.ledger.registered().contains(FCM_TOKEN));
	assert_eq!(
		sent_paths(&device),
		[
			"DELETE /v3/push-tokens/fid%3AAPA91bX",
			"POST /v3/gcm-push-tokens"
		]
	);
}
