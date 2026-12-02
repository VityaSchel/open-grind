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

#[test]
fn a_registration_succeeds_only_on_a_2xx_answer() {
	for status in [200, 201, 204, 299] {
		assert_eq!(TokenCall::Register.answer(status), RelayAnswer::Accepted);
	}
	for status in [0, 199, 300, 400, 401, 404, 429, 500] {
		assert_eq!(
			TokenCall::Register.answer(status),
			RelayAnswer::Retryable,
			"{status} counted as registered"
		);
	}
}

#[test]
fn a_token_grindr_no_longer_knows_counts_as_unregistered() {
	for status in [200, 204, 404] {
		assert_eq!(TokenCall::Unregister.answer(status), RelayAnswer::Accepted);
	}
	for status in [0, 400, 401, 403, 429, 500, 503] {
		assert_eq!(
			TokenCall::Unregister.answer(status),
			RelayAnswer::Retryable,
			"{status} counted as unregistered"
		);
	}
}

#[test]
fn a_registration_posts_the_firebase_installation_before_the_colon() {
	let token = "fEJ0SZYSQm-bC1Zq:APA91bHqR-3xY_0:extra";
	let request = TokenCall::Register.request(token).unwrap();
	assert_eq!(request.method, Method::POST);
	assert_eq!(request.path, "/v3/gcm-push-tokens");
	assert_eq!(
		serde_json::to_value(request.body.unwrap()).unwrap(),
		serde_json::json!({
			"vendorProvidedIdentifier": "fEJ0SZYSQm-bC1Zq",
			"token": token,
		})
	);
}

#[test]
fn an_unregistration_deletes_the_token_without_a_body() {
	let request = TokenCall::Unregister.request("fid:APA91b").unwrap();
	assert_eq!(request.method, Method::DELETE);
	assert_eq!(request.path, "/v3/push-tokens/fid%3AAPA91b");
	assert_eq!(request.body, None);
}

#[test]
fn a_token_that_is_not_a_grindr_registration_pair_is_not_registered() {
	for token in [
		"",
		"APA91bHqR3xY0",
		":APA91bHqR3xY0",
		"fEJ0SZYSQm:",
		"fEJ0SZYS Qm:APA91b",
		"fEJ0SZYSQm:APA91b\n",
		"fEJ0SZYSQm:APA91bé",
	] {
		assert_eq!(
			TokenCall::Register.request(token),
			None,
			"{token:?} was accepted"
		);
	}
}

#[test]
fn the_unregister_path_encodes_the_token_like_encode_uri_component() {
	assert_eq!(
		unregister_path("fid-1_a.b:APA91b~x*y'z(1)!"),
		"/v3/push-tokens/fid-1_a.b%3AAPA91b~x*y'z(1)!"
	);
	assert_eq!(
		unregister_path("a/b?c#d e%f+g&h"),
		"/v3/push-tokens/a%2Fb%3Fc%23d%20e%25f%2Bg%26h"
	);
	assert_eq!(unregister_path("é"), "/v3/push-tokens/%C3%A9");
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
