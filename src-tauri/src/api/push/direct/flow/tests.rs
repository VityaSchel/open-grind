use std::sync::atomic::Ordering;

use push_client::{
	Answered, Confirmation, Conflict, PushError as ServerError, Registration,
	VerificationFailure,
};
use push_store::KeySlot;
use relay_protocol::fixtures::REFERENCE_PUBLIC;
use relay_protocol::{CheckTrigger, RelayKey};
use serde_json::json;
use tokio::time::Instant;

use super::super::test_support::{
	first_boot, locked, other_boot, unavailable, FakeDevice, CUSTOM_SERVER,
	DEVICE_TOKEN, FCM_TOKEN, NOW, OFFICIAL_SERVER, OTHER_DEVICE_TOKEN, PROFILE,
	PROOF_CODE,
};
use super::*;
use crate::api::push::alone_in_the_grindr_lane;

fn reference_key() -> RelayKey {
	RelayKey::from_hex(REFERENCE_PUBLIC).unwrap()
}

async fn paired() -> FakeDevice {
	let device = FakeDevice::new();
	locked(&device.script().keys).push_back(Ok(first_boot()));
	enable(&device, PROFILE).await.unwrap();
	device
}

fn pinned(device: &FakeDevice) -> Option<RelayKey> {
	reach_ledger(device).relay_key()
}

fn reach_ledger(
	device: &FakeDevice,
) -> &'static Ledger<DirectStore<FakeDevice>> {
	match reach(device) {
		Reach::Ready(relay) => relay.ledger,
		Reach::NotApplicable | Reach::Unavailable => panic!("no relay"),
	}
}

fn answered(
	outcome: Result<Registration, ServerError>,
	keys: Option<ServerKeys>,
) -> Answered<Registration> {
	Answered { outcome, keys }
}

#[tokio::test(start_paused = true)]
async fn turning_on_enrolls_fresh_keys_proves_them_and_commits_key_and_token_together(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;

	let ledger = reach_ledger(&device);
	assert!(ledger.paired());
	assert!(pinned(&device) == Some(reference_key()));
	assert_eq!(ledger.fcm_token().as_deref(), Some(FCM_TOKEN));
	assert_eq!(ledger.profile_id().as_deref(), Some(PROFILE));
	let enrolled = locked(&device.script().enrolled).clone();
	assert_eq!(enrolled.len(), 1);
	let committed =
		device.store().ua_keys(KeySlot::Committed).unwrap().unwrap();
	assert_eq!(committed.p256dh(), enrolled[0].p256dh);
	assert_eq!(
		ledger.enrollment().unwrap().to.as_deref(),
		Some(DEVICE_TOKEN)
	);
	assert!(matches!(device.store().ua_keys(KeySlot::Setup), Ok(None)));
	assert!(device.store().setup_relay_key().is_none());
	assert_eq!(locked(&device.script().confirmed).as_slice(), [PROOF_CODE]);
	let settings = device.store().settings();
	assert!(settings.enabled);
	assert_eq!(settings.language.as_deref(), Some("de"));
}

#[tokio::test(start_paused = true)]
async fn the_extension_shows_nothing_until_notifications_are_chosen_for_fast_mode(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	device.save_choices(Choices::default());
	locked(&device.script().keys).push_back(Ok(first_boot()));
	enable(&device, PROFILE).await.unwrap();
	assert!(!device.store().settings().enabled);

	choose(
		&device,
		Choices {
			notifications: true,
			fast_source: Some(FastSource::Relay),
			..Choices::default()
		},
	);
	assert!(device.store().settings().enabled);
}

#[tokio::test(start_paused = true)]
async fn without_an_apns_token_nothing_is_set_up() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	*locked(&device.0.device_token) = None;
	locked(&device.script().keys).push_back(Ok(first_boot()));

	assert_eq!(
		enable(&device, PROFILE).await,
		Err(PushError::ApnsRegistrationFailed)
	);
	assert!(locked(&device.script().enrolled).is_empty());
	assert!(!reach_ledger(&device).paired());
}

#[tokio::test(start_paused = true)]
async fn a_setup_against_an_unapproved_image_or_a_failed_check_says_which() {
	let _lane = alone_in_the_grindr_lane().await;
	for (failure, reason) in [
		(
			VerificationFailure::DigestNotAllowed,
			PushError::RelayServerOutdated,
		),
		(
			VerificationFailure::KeysBinding,
			PushError::RelayServerUnverified,
		),
	] {
		let device = FakeDevice::new();
		locked(&device.script().keys)
			.push_back(Err(ServerError::Verification(failure)));

		assert_eq!(enable(&device, PROFILE).await, Err(reason));
		assert!(locked(&device.script().enrolled).is_empty(), "{failure:?}");
	}
}

#[tokio::test(start_paused = true)]
async fn a_paired_phone_stops_on_an_unapproved_image_or_a_failed_check_and_deletes_its_tokens(
) {
	let _lane = alone_in_the_grindr_lane().await;
	for (failure, stop) in [
		(VerificationFailure::DigestNotAllowed, RelayStop::Outdated),
		(VerificationFailure::KeysBinding, RelayStop::Unverified),
	] {
		let device = paired().await;
		register(&device).await.unwrap();
		locked(&device.script().lookups)
			.push_back(answered(Err(ServerError::Verification(failure)), None));

		let status = maintain_for_app(&device).await;
		tokio::time::sleep(Duration::from_secs(1)).await;

		assert_eq!(status.stopped, Some(stop), "{failure:?}");
		assert!(!status.paired, "{failure:?}");
		assert!(device.unregistered().contains(&FCM_TOKEN.to_owned()));
		assert!(
			locked(&device.script().unenrolled).is_empty(),
			"{failure:?}"
		);
		assert!(!device.store().settings().enabled, "{failure:?}");
		assert_eq!(device.choices().fast_source, None, "{failure:?}");
	}
}

async fn stopped_as_unverified_by_a_background_check() -> FakeDevice {
	let device = paired().await;
	locked(&device.script().lookups).push_back(answered(
		Err(ServerError::Verification(VerificationFailure::KeysBinding)),
		None,
	));
	refreshed(&device).await;
	assert!(!status(&device).await.paired);
	device
}

#[tokio::test(start_paused = true)]
async fn a_stop_found_while_the_app_was_not_asking_keeps_its_reason_for_the_app(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = stopped_as_unverified_by_a_background_check().await;
	maintain(&device, CheckTrigger::AppOpened).await;

	let stopped = maintain_for_app(&device).await.stopped;

	assert_eq!(stopped, Some(RelayStop::Unverified));
	assert_eq!(maintain_for_app(&device).await.stopped, None);
}

#[tokio::test(start_paused = true)]
async fn an_update_to_another_push_server_keeps_its_notice_until_the_app_asks()
{
	let _lane = alone_in_the_grindr_lane().await;
	let updated = paired().await.relaunched(CUSTOM_SERVER);
	maintain(&updated, CheckTrigger::AppOpened).await;

	let stopped = maintain_for_app(&updated).await.stopped;

	assert_eq!(stopped, Some(RelayStop::ServerChanged));
}

#[tokio::test(start_paused = true)]
async fn a_stop_not_yet_told_outlives_a_new_setup_and_is_told_once() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = stopped_as_unverified_by_a_background_check().await;
	locked(&device.script().keys).push_back(Ok(first_boot()));
	enable(&device, PROFILE).await.unwrap();

	let status = maintain_for_app(&device).await;

	assert!(status.paired);
	assert_eq!(status.stopped, Some(RelayStop::Unverified));
	assert_eq!(maintain_for_app(&device).await.stopped, None);
}

#[tokio::test(start_paused = true)]
async fn a_proof_that_never_arrives_leaves_no_setup_behind() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	device.script().prove.store(false, Ordering::SeqCst);
	locked(&device.script().keys).push_back(Ok(first_boot()));

	assert_eq!(
		enable(&device, PROFILE).await,
		Err(PushError::RelayServerUnavailable)
	);
	assert!(locked(&device.script().confirmed).is_empty());
	assert!(matches!(device.store().ua_keys(KeySlot::Setup), Ok(None)));
	assert!(device.store().setup_relay_key().is_none());
	assert!(!reach_ledger(&device).paired());
}

#[tokio::test(start_paused = true)]
async fn a_server_that_answers_later_is_tried_again_within_two_minutes() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	locked(&device.script().keys).push_back(Ok(first_boot()));
	locked(&device.script().enrolls).extend([Err(unavailable()), Ok(())]);

	enable(&device, PROFILE).await.unwrap();
	assert_eq!(locked(&device.script().enrolled).len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_full_destination_is_refused_by_name() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	locked(&device.script().keys).push_back(Ok(first_boot()));
	locked(&device.script().enrolls)
		.push_back(Err(ServerError::Conflict(Conflict::DestinationFull)));

	assert_eq!(
		enable(&device, PROFILE).await,
		Err(PushError::RelayDestinationFull)
	);
}

#[tokio::test(start_paused = true)]
async fn a_token_still_registering_is_taken_only_from_the_boot_that_enrolled() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	locked(&device.script().keys).push_back(Ok(first_boot()));
	locked(&device.script().confirms).push_back(Ok(Confirmation::Registering));
	locked(&device.script().lookups).extend([
		answered(Ok(Registration::Registering), Some(first_boot())),
		answered(
			Ok(Registration::Ready(FCM_TOKEN.to_owned())),
			Some(first_boot()),
		),
	]);

	enable(&device, PROFILE).await.unwrap();
	assert_eq!(
		reach_ledger(&device).fcm_token().as_deref(),
		Some(FCM_TOKEN)
	);

	let other = FakeDevice::new();
	locked(&other.script().keys).push_back(Ok(first_boot()));
	locked(&other.script().confirms).push_back(Ok(Confirmation::Registering));
	locked(&other.script().lookups).push_back(answered(
		Ok(Registration::Ready(FCM_TOKEN.to_owned())),
		Some(other_boot()),
	));

	assert_eq!(
		enable(&other, PROFILE).await,
		Err(PushError::RelayServerUnavailable)
	);
	assert!(!reach_ledger(&other).paired());
	let enrolled = locked(&other.script().enrolled)[0].p256dh.clone();
	assert!(reach_ledger(&other)
		.orphaned_records()
		.iter()
		.any(|record| record.p256dh == enrolled));
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_setup_stops_waiting_for_its_proof() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	device.script().prove.store(false, Ordering::SeqCst);
	locked(&device.script().keys).push_back(Ok(first_boot()));
	let canceller = device.clone();
	tokio::spawn(async move {
		tokio::time::sleep(Duration::from_secs(3)).await;
		cancel(&canceller);
	});

	assert_eq!(
		enable(&device, PROFILE).await,
		Err(PushError::RelayCancelled)
	);
	assert!(matches!(device.store().ua_keys(KeySlot::Setup), Ok(None)));
}

#[tokio::test(start_paused = true)]
async fn a_pairing_the_server_forgot_enrolls_again_under_the_key_that_said_gone(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	register(&device).await.unwrap();
	let next = other_boot();
	locked(&device.script().lookups)
		.push_back(answered(Err(ServerError::Gone), Some(next.clone())));
	locked(&device.script().confirms)
		.push_back(Ok(Confirmation::Token("fid:next".to_owned())));

	maintain(&device, CheckTrigger::AppOpened).await;

	let ledger = reach_ledger(&device);
	assert!(pinned(&device) == Some(next.relay_key));
	assert_eq!(ledger.fcm_token().as_deref(), Some("fid:next"));
	assert_eq!(locked(&device.script().enrolled).len(), 2);
	assert!(device.registered().contains(&"fid:next".to_owned()));
	assert!(device.unregistered().contains(&FCM_TOKEN.to_owned()));
}

#[tokio::test(start_paused = true)]
async fn a_live_record_answered_under_another_key_counts_as_gone() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	let next = other_boot();
	locked(&device.script().lookups).push_back(answered(
		Ok(Registration::Ready(FCM_TOKEN.to_owned())),
		Some(next.clone()),
	));

	maintain(&device, CheckTrigger::AppOpened).await;

	assert!(pinned(&device) == Some(next.relay_key));
}

#[tokio::test(start_paused = true)]
async fn a_lookup_under_the_pinned_key_adopts_a_new_token() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	register(&device).await.unwrap();
	locked(&device.script().lookups).push_back(answered(
		Ok(Registration::Ready("fid:newer".to_owned())),
		Some(first_boot()),
	));

	maintain(&device, CheckTrigger::AppOpened).await;

	assert!(pinned(&device) == Some(reference_key()));
	assert_eq!(
		reach_ledger(&device).fcm_token().as_deref(),
		Some("fid:newer")
	);
	assert_eq!(locked(&device.script().enrolled).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_new_apns_token_enrolls_fresh_keys_and_retires_the_old_record() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	let old = reach_ledger(&device).enrollment().unwrap();
	*locked(&device.0.device_token) = Some(OTHER_DEVICE_TOKEN.to_owned());
	locked(&device.script().keys).push_back(Ok(first_boot()));

	device_token_arrived(&device, OTHER_DEVICE_TOKEN).await;

	let enrollment = reach_ledger(&device).enrollment().unwrap();
	assert_eq!(enrollment.to.as_deref(), Some(OTHER_DEVICE_TOKEN));
	assert_ne!(enrollment.p256dh, old.p256dh);
	assert!(locked(&device.script().unenrolled)
		.iter()
		.any(|record| record.p256dh == old.p256dh));
}

#[tokio::test(start_paused = true)]
async fn a_wake_signed_by_the_pinned_key_starts_a_wake_notice_and_asks_for_a_later_check(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	let keys = device.store().ua_keys(KeySlot::Committed).unwrap().unwrap();
	let wake = device.record(&keys, &json!({"type": "reenroll", "ts": NOW}));

	assert!(received(&device, Some(&wake)).await);
	assert!(device.wake_notice().is_some());
	assert!(device.submitted().contains(&(NOW + 60 + 120)));
	let run = reach_ledger(&device).reenroll_run().unwrap();
	assert_eq!((run.since, run.tries), (NOW, 0));
	assert!(!received(&device, Some(&wake)).await);
}

#[tokio::test(start_paused = true)]
async fn a_stale_or_unpinned_wake_changes_nothing() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	let keys = device.store().ua_keys(KeySlot::Committed).unwrap().unwrap();
	let stale =
		device.record(&keys, &json!({"type": "reenroll", "ts": NOW - 7200}));
	assert!(!received(&device, Some(&stale)).await);

	let other = generate_keys().unwrap();
	let unpinned =
		device.record(&other, &json!({"type": "reenroll", "ts": NOW}));
	assert!(!received(&device, Some(&unpinned)).await);
	assert!(device.wake_notice().is_none());
}

#[tokio::test(start_paused = true)]
async fn a_failed_reenrollment_after_a_wake_posts_one_notice_until_it_reenrolls(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	device.save_wake_notice(Some(WakeNotice { shown: false }));
	device.script().enroll_down.store(true, Ordering::SeqCst);
	for _ in 0..2 {
		device.0.now.fetch_add(600, Ordering::SeqCst);
		locked(&device.script().lookups)
			.push_back(answered(Err(ServerError::Gone), Some(other_boot())));
		refreshed(&device).await;
	}
	assert_eq!(device.notices(), (1, 0));

	device.script().enroll_down.store(false, Ordering::SeqCst);
	device.0.now.fetch_add(600, Ordering::SeqCst);
	let next = other_boot();
	locked(&device.script().lookups)
		.push_back(answered(Err(ServerError::Gone), Some(next.clone())));
	refreshed(&device).await;

	assert!(pinned(&device) == Some(next.relay_key));
	assert!(device.wake_notice().is_none());
	assert_eq!(device.notices(), (1, 1));
}

#[tokio::test(start_paused = true)]
async fn a_failed_reenrollment_in_front_posts_no_notice() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	device.save_wake_notice(Some(WakeNotice { shown: false }));
	locked(&device.script().lookups)
		.push_back(answered(Err(ServerError::Gone), Some(other_boot())));
	device.script().prove.store(false, Ordering::SeqCst);

	maintain(&device, CheckTrigger::AppOpened).await;

	assert_eq!(device.notices(), (0, 0));
}

#[tokio::test(start_paused = true)]
async fn a_resync_under_the_pinned_key_replaces_the_token_and_registers_it() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	register(&device).await.unwrap();
	let keys = device.store().ua_keys(KeySlot::Committed).unwrap().unwrap();
	let resync = device.record(
		&keys,
		&json!({"type": "resync", "ts": NOW + 5, "fcmToken": "fid:resynced", "relayKey": REFERENCE_PUBLIC}),
	);

	assert!(received(&device, Some(&resync)).await);
	assert_eq!(
		reach_ledger(&device).fcm_token().as_deref(),
		Some("fid:resynced")
	);
	assert!(device.registered().contains(&"fid:resynced".to_owned()));
}

#[tokio::test(start_paused = true)]
async fn a_proof_for_the_setup_keys_that_arrives_as_a_background_push_is_handed_over(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	status(&device).await;
	let store = device.store();
	let keys = generate_keys().unwrap();
	store
		.begin_setup(Setup {
			keys: &keys,
			relay_key: &reference_key(),
		})
		.unwrap();
	let proof = device.record(
		&keys,
		&json!({"type": "proof", "ts": NOW, "code": PROOF_CODE}),
	);

	assert!(received(&device, Some(&proof)).await);
	assert_eq!(
		store.take_proof(&keys.p256dh()).unwrap().as_deref(),
		Some(PROOF_CODE)
	);
}

#[tokio::test(start_paused = true)]
async fn signing_out_deletes_the_grindr_tokens_unenrolls_and_forgets_every_key()
{
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	register(&device).await.unwrap();
	let record = reach_ledger(&device).enrollment().unwrap().record();

	released(
		&device,
		Some(PROFILE),
		Instant::now() + Duration::from_secs(20),
	)
	.await;

	assert!(device.unregistered().contains(&FCM_TOKEN.to_owned()));
	assert!(locked(&device.script().unenrolled)
		.iter()
		.any(|unenrolled| unenrolled.p256dh == record.p256dh));
	assert!(!reach_ledger(&device).paired());
	assert!(matches!(
		device.store().ua_keys(KeySlot::Committed),
		Ok(None)
	));
	assert!(!device.store().settings().enabled);
	assert_eq!(device.0.cleared.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn another_account_signing_out_leaves_the_pairing_alone() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;

	released(
		&device,
		Some("999"),
		Instant::now() + Duration::from_secs(20),
	)
	.await;

	assert!(reach_ledger(&device).paired());
	assert!(locked(&device.script().unenrolled).is_empty());
}

#[tokio::test(start_paused = true)]
async fn forgetting_unenrolls_the_record_and_quiets_the_extension() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	let record = reach_ledger(&device).enrollment().unwrap().record();

	forget(&device).await.unwrap();

	assert!(!status(&device).await.paired);
	assert!(!device.store().settings().enabled);
	assert!(locked(&device.script().unenrolled)
		.iter()
		.any(|unenrolled| unenrolled.p256dh == record.p256dh));
}

#[tokio::test(start_paused = true)]
async fn each_category_follows_its_own_switch() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	set_category(&device, "taps", false).unwrap();

	let categories = categories(&device).unwrap();
	assert_eq!(
		categories
			.iter()
			.map(|category| (category.category.as_str(), category.enabled))
			.collect::<Vec<_>>(),
		[("messages", true), ("taps", false)]
	);
	assert_eq!(
		set_category(&device, "albums", true),
		Err(PushError::Failed)
	);
}

#[tokio::test(start_paused = true)]
async fn a_build_that_delivers_through_the_helper_answers_unsupported() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	device.0.applicable.store(false, Ordering::SeqCst);

	let unsupported = Err(PushError::UnsupportedPlatform);
	assert_eq!(enable(&device, PROFILE).await, unsupported);
	assert_eq!(register(&device).await, unsupported);
	assert_eq!(unregister(&device).await, unsupported);
	assert_eq!(forget(&device).await, unsupported);
	assert_eq!(drop_orphans(&device).await, unsupported);
	assert_eq!(set_category(&device, MESSAGES, false), unsupported);
	assert_eq!(status(&device).await, RelayStatus::UNPAIRED);
	assert_eq!(maintain_for_app(&device).await, RelayStatus::UNPAIRED);
}

#[tokio::test(start_paused = true)]
async fn unregistering_deletes_the_grindr_tokens_and_keeps_the_pairing_retired()
{
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	register(&device).await.unwrap();

	unregister(&device).await.unwrap();

	assert!(device.unregistered().contains(&FCM_TOKEN.to_owned()));
	assert!(reach_ledger(&device).retiring());
	assert!(!reach_ledger(&device).registration_due());
}

#[tokio::test(start_paused = true)]
async fn a_sign_out_the_app_quit_in_registers_the_token_again_at_the_next_launch(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	register(&device).await.unwrap();
	unregister(&device).await.unwrap();

	let relaunched = device.relaunched(OFFICIAL_SERVER);

	assert!(status(&relaunched).await.paired);
	assert!(!reach_ledger(&relaunched).retiring());
	assert!(reach_ledger(&relaunched).registration_due());
	register(&relaunched).await.unwrap();
	assert!(!reach_ledger(&relaunched).registration_due());
}

#[tokio::test(start_paused = true)]
async fn a_turn_off_the_app_quit_in_registers_nothing_at_the_next_launch() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	register(&device).await.unwrap();
	choose(
		&device,
		Choices {
			notifications: false,
			..choices(&device)
		},
	);
	unregister(&device).await.unwrap();
	let registered = device.registered();

	let relaunched = device.relaunched(OFFICIAL_SERVER);
	maintain(&relaunched, CheckTrigger::AppOpened).await;

	assert_eq!(relaunched.registered(), registered);
}

#[tokio::test(start_paused = true)]
async fn dropping_orphans_forgets_tokens_left_by_a_forgotten_pairing() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	register(&device).await.unwrap();
	reach_ledger(&device).forget(None).unwrap();
	assert!(reach_ledger(&device).orphans().is_some());

	drop_orphans(&device).await.unwrap();

	assert!(reach_ledger(&device).orphans().is_none());
}

#[tokio::test(start_paused = true)]
async fn a_choice_reads_back_as_it_was_made() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	let wanted = Choices {
		notifications: true,
		mode: PushMode::Fast,
		fast_source: Some(FastSource::Relay),
	};
	choose(&device, wanted);

	assert_eq!(choices(&device), wanted);
}

#[tokio::test(start_paused = true)]
async fn an_update_to_another_push_server_stops_fast_mode_sends_the_new_server_nothing_and_says_so_once(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	register(&device).await.unwrap();
	reach_ledger(&device)
		.queue_unenroll(&RelayRecord {
			p256dh: "BQueued".to_owned(),
			credential: Credential::Auth("queued".to_owned()),
		})
		.unwrap();
	let updated = device.relaunched(CUSTOM_SERVER);

	let status = maintain_for_app(&updated).await;
	tokio::time::sleep(Duration::from_secs(1)).await;

	assert_eq!(status.stopped, Some(RelayStop::ServerChanged));
	assert!(!status.paired);
	assert_eq!(updated.choices().fast_source, None);
	assert_eq!(updated.choices().mode, PushMode::Slow);
	assert!(updated.unregistered().contains(&FCM_TOKEN.to_owned()));
	assert!(locked(&updated.script().unenrolled).is_empty());
	assert!(reach_ledger(&updated).orphaned_records().is_empty());
	assert!(!updated.store().settings().enabled);
	assert_eq!(maintain_for_app(&updated).await.stopped, None);
	assert_eq!(
		maintain_for_app(&updated.relaunched(CUSTOM_SERVER))
			.await
			.stopped,
		None
	);
}

#[tokio::test(start_paused = true)]
async fn a_pairing_stored_before_servers_were_remembered_counts_as_made_with_push_opengrind_org(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	assert_eq!(
		device.store().string(SERVER).as_deref(),
		Some(OFFICIAL_SERVER)
	);
	device
		.store()
		.edit(vec![Edit::Remove {
			key: SERVER.to_owned(),
		}])
		.unwrap();

	let official = device.relaunched(OFFICIAL_SERVER);
	assert!(status(&official).await.paired);
	assert_eq!(official.choices().fast_source, Some(FastSource::Relay));
	assert!(!official.server_change_notice());

	let custom = device.relaunched(CUSTOM_SERVER);
	assert!(!status(&custom).await.paired);
	assert!(custom.server_change_notice());
}

#[tokio::test(start_paused = true)]
async fn a_pairing_made_with_the_server_of_this_build_stays_after_a_relaunch() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	let relaunched = device.relaunched("https://push.opengrind.org/");

	assert!(status(&relaunched).await.paired);
	assert!(!relaunched.server_change_notice());
	assert_eq!(relaunched.choices(), device.choices());
}

#[tokio::test(start_paused = true)]
async fn an_image_without_the_stable_label_pauses_deleting_the_grindr_token_and_a_passing_check_resumes(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	register(&device).await.unwrap();
	let choices_before = device.choices();
	locked(&device.script().lookups)
		.push_back(answered(Err(ServerError::Paused), None));

	let status = maintain_for_app(&device).await;

	let ledger = reach_ledger(&device);
	assert!(ledger.paused());
	assert!(status.paired);
	assert_eq!(status.stopped, None);
	assert!(device.unregistered().contains(&FCM_TOKEN.to_owned()));
	assert_eq!(locked(&device.script().enrolled).len(), 1);
	assert!(locked(&device.script().unenrolled).is_empty());
	assert_eq!(device.choices(), choices_before);
	assert!(pinned(&device) == Some(reference_key()));

	device.0.now.fetch_add(1000, Ordering::SeqCst);
	locked(&device.script().lookups).push_back(answered(
		Ok(Registration::Ready(FCM_TOKEN.to_owned())),
		Some(first_boot()),
	));
	maintain(&device, CheckTrigger::AppOpened).await;

	assert!(!reach_ledger(&device).paused());
	assert_eq!(
		device
			.registered()
			.iter()
			.filter(|token| *token == FCM_TOKEN)
			.count(),
		2
	);
}

#[tokio::test(start_paused = true)]
async fn a_setup_against_an_image_without_the_stable_label_fails_at_once_without_a_stop(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	locked(&device.script().keys).push_back(Err(ServerError::Paused));
	assert_eq!(
		enable(&device, PROFILE).await,
		Err(PushError::RelayServerUnavailable)
	);
	assert!(locked(&device.script().enrolled).is_empty());

	locked(&device.script().keys).push_back(Ok(first_boot()));
	locked(&device.script().enrolls).push_back(Err(ServerError::Paused));
	assert_eq!(
		enable(&device, PROFILE).await,
		Err(PushError::RelayServerUnavailable)
	);
	assert_eq!(locked(&device.script().enrolled).len(), 1);
	assert!(matches!(device.store().ua_keys(KeySlot::Setup), Ok(None)));
	assert_eq!(maintain_for_app(&device).await.stopped, None);
}

#[tokio::test(start_paused = true)]
async fn an_unenroll_a_paused_server_refuses_stays_queued() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	let record = reach_ledger(&device).enrollment().unwrap().record();
	locked(&device.script().unenrolls).push_back(Err(ServerError::Paused));

	forget(&device).await.unwrap();

	assert!(reach_ledger(&device).orphaned_records().contains(&record));
}

#[tokio::test(start_paused = true)]
async fn a_moved_device_token_whose_keys_lack_the_stable_label_pauses_once_per_check(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	register(&device).await.unwrap();
	*locked(&device.0.device_token) = Some(OTHER_DEVICE_TOKEN.to_owned());
	locked(&device.script().keys)
		.extend([Err(ServerError::Paused), Err(ServerError::Paused)]);

	device_token_arrived(&device, OTHER_DEVICE_TOKEN).await;

	let ledger = reach_ledger(&device);
	assert!(ledger.paused());
	assert!(device.unregistered().contains(&FCM_TOKEN.to_owned()));
	assert_eq!(locked(&device.script().enrolled).len(), 1);
	assert_eq!(device.notices(), (0, 0));

	maintain(&device, CheckTrigger::AppOpened).await;
	assert_eq!(locked(&device.script().keys).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_moved_device_token_resumes_a_pause_once_the_keys_pass() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	reach_ledger(&device).pause().unwrap();
	device.0.now.fetch_add(1000, Ordering::SeqCst);
	*locked(&device.0.device_token) = Some(OTHER_DEVICE_TOKEN.to_owned());
	locked(&device.script().keys).push_back(Ok(first_boot()));
	device.script().enroll_down.store(true, Ordering::SeqCst);

	device_token_arrived(&device, OTHER_DEVICE_TOKEN).await;

	assert!(!reach_ledger(&device).paused());
}

#[tokio::test(start_paused = true)]
async fn a_moved_device_token_whose_enrollment_meets_a_paused_server_pauses() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	*locked(&device.0.device_token) = Some(OTHER_DEVICE_TOKEN.to_owned());
	locked(&device.script().keys).push_back(Ok(first_boot()));
	locked(&device.script().enrolls).push_back(Err(ServerError::Paused));

	device_token_arrived(&device, OTHER_DEVICE_TOKEN).await;

	assert!(reach_ledger(&device).paused());
	assert_eq!(locked(&device.script().enrolled).len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_registering_token_polled_from_a_paused_server_pauses_without_the_wake_notice(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	device.save_wake_notice(Some(WakeNotice { shown: false }));
	locked(&device.script().lookups).extend([
		answered(Err(ServerError::Gone), Some(other_boot())),
		answered(Err(ServerError::Paused), None),
	]);
	locked(&device.script().confirms).push_back(Ok(Confirmation::Registering));

	refreshed(&device).await;

	assert!(reach_ledger(&device).paused());
	assert_eq!(device.notices(), (0, 0));
}

#[tokio::test(start_paused = true)]
async fn a_setup_a_crashed_process_left_behind_is_abandoned_and_its_record_unenrolled(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = FakeDevice::new();
	let keys = generate_keys().unwrap();
	device
		.store()
		.begin_setup(Setup {
			keys: &keys,
			relay_key: &reference_key(),
		})
		.unwrap();

	maintain(&device, CheckTrigger::AppOpened).await;

	assert!(matches!(device.store().ua_keys(KeySlot::Setup), Ok(None)));
	assert!(device.store().setup_relay_key().is_none());
	assert!(locked(&device.script().unenrolled)
		.iter()
		.any(|record| record.p256dh == keys.p256dh()
			&& record.credential == Credential::Auth(keys.auth())));
}

#[tokio::test(start_paused = true)]
async fn a_failed_reenrollment_tries_again_by_the_plan_and_a_success_ends_the_run(
) {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	device.script().enroll_down.store(true, Ordering::SeqCst);
	locked(&device.script().lookups)
		.push_back(answered(Err(ServerError::Gone), Some(other_boot())));

	refreshed(&device).await;

	let run = reach_ledger(&device).reenroll_run().unwrap();
	assert_eq!(run.tries, 1);
	let now = device.now_seconds();
	assert!(device.submitted().contains(&(now + 60)));

	device.script().enroll_down.store(false, Ordering::SeqCst);
	device.0.now.fetch_add(120, Ordering::SeqCst);
	let next = other_boot();
	locked(&device.script().lookups)
		.push_back(answered(Err(ServerError::Gone), Some(next.clone())));
	refreshed(&device).await;

	assert!(pinned(&device) == Some(next.relay_key));
	assert_eq!(reach_ledger(&device).reenroll_run(), None);
}

#[tokio::test(start_paused = true)]
async fn a_run_past_its_window_asks_for_no_more_tries() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	let ledger = reach_ledger(&device);
	ledger.begin_reenroll().unwrap();
	device.0.now.fetch_add(
		relay_protocol::REENROLL_WINDOW_SECONDS - 30,
		Ordering::SeqCst,
	);
	device.script().enroll_down.store(true, Ordering::SeqCst);
	locked(&device.script().lookups)
		.push_back(answered(Err(ServerError::Gone), Some(other_boot())));

	refreshed(&device).await;

	assert_eq!(ledger.reenroll_run(), None);
}

#[tokio::test(start_paused = true)]
async fn a_paused_server_spaces_the_next_refresh_of_a_run_by_the_plan() {
	let _lane = alone_in_the_grindr_lane().await;
	let device = paired().await;
	let ledger = reach_ledger(&device);
	ledger.begin_reenroll().unwrap();
	locked(&device.script().lookups)
		.push_back(answered(Err(ServerError::Paused), None));

	refreshed(&device).await;

	assert!(ledger.paused());
	let run = ledger.reenroll_run().unwrap();
	assert_eq!(run.tries, 1);
	let now = device.now_seconds();
	assert_eq!(device.submitted().last(), Some(&(now + 60)));
}
