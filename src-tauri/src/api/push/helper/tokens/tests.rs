use relay_protocol::RelayAnswer;

use super::*;
use crate::api::push::helper::test_support::{
	FakeGrindr, TokioSpawner, PROFILE,
};

fn registry(grindr: &FakeGrindr) -> GrindrRegistry<FakeGrindr, TokioSpawner> {
	GrindrRegistry {
		calls: grindr.clone(),
		spawner: TokioSpawner,
	}
}

#[tokio::test]
async fn only_the_paired_account_reaches_grindr() {
	let grindr = FakeGrindr::default();
	let registry = registry(&grindr);
	grindr.0.sign_in(Some("43"));
	assert_eq!(
		registry.register("fid:APA91b", PROFILE).await,
		RelayAnswer::AccountChanged
	);
	assert_eq!(
		registry.unregister("fid:APA91b", PROFILE).await,
		RelayAnswer::AccountChanged
	);
	grindr.0.sign_in(None);
	assert_eq!(
		registry.unregister("fid:APA91b", PROFILE).await,
		RelayAnswer::AccountChanged
	);
	grindr.0.sign_in(Some(PROFILE));
	grindr.0.lose_the_client(true);
	assert_eq!(
		registry.register("fid:APA91b", PROFILE).await,
		RelayAnswer::Retryable
	);
	assert_eq!(
		registry.unregister("fid:APA91b", PROFILE).await,
		RelayAnswer::Retryable
	);
	assert_eq!(grindr.0.sent(), []);
	grindr.0.lose_the_client(false);
	grindr.0.set_status(404);
	assert_eq!(
		registry.unregister("fid:APA91b", PROFILE).await,
		RelayAnswer::Accepted
	);
	assert_eq!(
		registry.register("fid:APA91b", PROFILE).await,
		RelayAnswer::Retryable
	);
	assert_eq!(
		grindr
			.0
			.sent_while_signed_in()
			.into_iter()
			.map(|(_, signed_in)| signed_in)
			.collect::<Vec<_>>(),
		[Some(PROFILE.to_owned()), Some(PROFILE.to_owned())]
	);
}

#[tokio::test]
async fn a_token_that_is_not_a_registration_pair_never_reaches_grindr() {
	let grindr = FakeGrindr::default();
	assert_eq!(
		registry(&grindr).register("APA91b", PROFILE).await,
		RelayAnswer::Retryable
	);
	assert_eq!(grindr.0.sent(), []);
}

#[tokio::test(start_paused = true)]
async fn a_bounded_delete_gives_up_waiting_but_its_request_still_finishes() {
	let grindr = FakeGrindr::default();
	grindr.0.set_delay(Duration::from_secs(30));
	let started = tokio::time::Instant::now();
	assert_eq!(
		registry(&grindr)
			.unregister_within("fid:APA91b", PROFILE, 5_000)
			.await,
		None
	);
	assert_eq!(started.elapsed(), Duration::from_secs(5));
	assert_eq!(grindr.0.answered(), 0);
	tokio::time::sleep(Duration::from_secs(30)).await;
	assert_eq!(grindr.0.answered(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_bounded_delete_answered_in_time_reports_its_answer() {
	let grindr = FakeGrindr::default();
	grindr.0.set_delay(Duration::from_secs(1));
	assert_eq!(
		registry(&grindr)
			.unregister_within("fid:APA91b", PROFILE, 5_000)
			.await,
		Some(RelayAnswer::Accepted)
	);
	for limit in [0, -1] {
		assert_eq!(
			registry(&grindr)
				.unregister_within("fid:APA91b", PROFILE, limit)
				.await,
			None
		);
	}
}

async fn signing_in_after(grindr: &FakeGrindr, after: Duration, profile: &str) {
	tokio::time::sleep(after).await;
	grindr.0.sign_in(Some(profile));
}

#[tokio::test(start_paused = true)]
async fn a_delete_whose_account_leaves_meanwhile_answers_account_changed_and_still_finishes(
) {
	let grindr = FakeGrindr::default();
	grindr.0.set_delay(Duration::from_secs(30));
	let registry = registry(&grindr);
	let (answer, ()) = tokio::join!(
		registry.unregister("fid:APA91b", PROFILE),
		signing_in_after(&grindr, Duration::from_secs(5), "43"),
	);
	assert_eq!(answer, RelayAnswer::AccountChanged);
	assert_eq!(grindr.0.answered(), 0);
	tokio::time::sleep(Duration::from_secs(30)).await;
	assert_eq!(grindr.0.answered(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_registration_whose_account_leaves_meanwhile_answers_account_changed()
{
	let grindr = FakeGrindr::default();
	grindr.0.set_delay(Duration::from_secs(30));
	let registry = registry(&grindr);
	let (answer, ()) = tokio::join!(
		registry.register("fid:APA91b", PROFILE),
		signing_in_after(&grindr, Duration::from_secs(5), "43"),
	);
	assert_eq!(answer, RelayAnswer::AccountChanged);
	assert_eq!(grindr.0.answered(), 2);
}

fn sent(grindr: &FakeGrindr) -> Vec<(String, Option<String>)> {
	grindr
		.0
		.sent_while_signed_in()
		.into_iter()
		.map(|(request, signed_in)| {
			(format!("{} {}", request.method, request.path), signed_in)
		})
		.collect()
}

#[tokio::test(start_paused = true)]
async fn a_registration_landing_after_another_account_signed_in_is_withdrawn_under_theirs(
) {
	let grindr = FakeGrindr::default();
	grindr.0.set_delay(Duration::from_secs(30));
	let registry = registry(&grindr);
	let (answer, (), ()) = tokio::join!(
		registry.register("fid:APA91b", PROFILE),
		signing_in_after(&grindr, Duration::from_secs(5), "43"),
		signing_in_after(&grindr, Duration::from_secs(40), "44"),
	);
	assert_eq!(answer, RelayAnswer::AccountChanged);
	assert_eq!(
		sent(&grindr),
		[
			(
				"POST /v3/gcm-push-tokens".to_owned(),
				Some(PROFILE.to_owned())
			),
			(
				"DELETE /v3/push-tokens/fid%3AAPA91b".to_owned(),
				Some("43".to_owned())
			),
		]
	);
	assert_eq!(grindr.0.answered(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_registration_grindr_refused_after_the_account_left_withdraws_nothing(
) {
	let grindr = FakeGrindr::default();
	grindr.0.set_delay(Duration::from_secs(30));
	grindr.0.set_status(500);
	let registry = registry(&grindr);
	let (answer, ()) = tokio::join!(
		registry.register("fid:APA91b", PROFILE),
		signing_in_after(&grindr, Duration::from_secs(5), "43"),
	);
	assert_eq!(answer, RelayAnswer::Retryable);
	assert_eq!(sent(&grindr).len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_registration_landing_after_sign_out_has_no_session_to_withdraw_it() {
	let grindr = FakeGrindr::default();
	grindr.0.set_delay(Duration::from_secs(30));
	let registry = registry(&grindr);
	let (answer, ()) =
		tokio::join!(registry.register("fid:APA91b", PROFILE), async {
			tokio::time::sleep(Duration::from_secs(5)).await;
			grindr.0.sign_in(None);
		},);
	assert_eq!(answer, RelayAnswer::AccountChanged);
	assert_eq!(sent(&grindr).len(), 1);
}
