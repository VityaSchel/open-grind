use std::future::Future;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use serde::{Deserialize, Serialize};
use tauri::Manager;
use tokio::time::Instant;

use crate::api::client::replacement_device;
use crate::api::session_recovery::another_account_signed_in;
use crate::error::AppError;
use crate::media::MediaProxy;
use crate::state::AppState;
use crate::storage::{
	remember_sign_out, AuthStorage, DeviceStorage, SigningKeyStorage,
};
use crate::voice::{EndReason, VoiceRecorder};

pub mod hidden_account;

static ACCOUNT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

type AccountChange = tokio::sync::MutexGuard<'static, ()>;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignInResult {
	pub profile_id: String,
	pub restriction: Option<Restriction>,
}

impl From<grindr::SignInResult> for SignInResult {
	fn from(r: grindr::SignInResult) -> Self {
		Self {
			profile_id: r.profile_id,
			restriction: r.restriction.map(Restriction::from),
		}
	}
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Restriction {
	pub kind: String,
	pub region: Option<String>,
	pub reason: Option<String>,
	pub sub_reason: Option<String>,
	pub ends_at: Option<i64>,
}

impl Restriction {
	fn of_kind(kind: &str) -> Self {
		Self {
			kind: kind.to_owned(),
			..Self::default()
		}
	}
}

impl From<grindr::Restriction> for Restriction {
	fn from(r: grindr::Restriction) -> Self {
		match r {
			grindr::Restriction::AgeVerification { region, reason } => Self {
				region: Some(region_str(region).to_owned()),
				reason: Some(reason),
				..Self::of_kind("ageVerification")
			},
			grindr::Restriction::TimedBan(details) => Self {
				reason: details.reason,
				sub_reason: details.sub_reason,
				ends_at: details.expiry_time,
				..Self::of_kind("timedBan")
			},
			grindr::Restriction::TrustVendorRejected => {
				Self::of_kind("trustVendorRejected")
			}
			grindr::Restriction::Other(raw) => Self {
				reason: Some(raw),
				..Self::of_kind("other")
			},
			_ => Self::of_kind("other"),
		}
	}
}

fn region_str(region: grindr::VerificationRegion) -> &'static str {
	match region {
		grindr::VerificationRegion::Uk => "uk",
		grindr::VerificationRegion::Br => "br",
		grindr::VerificationRegion::Au => "au",
		_ => "other",
	}
}

#[tauri::command]
pub async fn sign_in_with_email(
	app: tauri::AppHandle,
	state: tauri::State<'_, AppState>,
	media: tauri::State<'_, MediaProxy>,
	email: String,
	password: String,
	captcha_token: Option<String>,
) -> Result<SignInResult, AppError> {
	let _one_at_a_time = end_existing_session(&app, &state, &media).await?;
	let client = state.client()?;
	let result = match captcha_token {
		Some(token) => {
			client
				.sign_in_with_email_captcha(&email, &password, &token)
				.await?
		}
		None => client.sign_in_with_email(&email, &password).await?,
	};
	Ok(SignInResult::from(result))
}

#[tauri::command]
pub async fn sign_in_with_google(
	app: tauri::AppHandle,
	state: tauri::State<'_, AppState>,
	media: tauri::State<'_, MediaProxy>,
) -> Result<SignInResult, AppError> {
	let access_token =
		super::google_oauth::fetch_google_access_token(&app).await?;
	let _one_at_a_time = end_existing_session(&app, &state, &media).await?;
	let result = state.client()?.sign_in_with_google(&access_token).await?;
	Ok(SignInResult::from(result))
}

#[tauri::command]
pub async fn sign_in_with_google_token(
	app: tauri::AppHandle,
	state: tauri::State<'_, AppState>,
	media: tauri::State<'_, MediaProxy>,
	token: String,
) -> Result<SignInResult, AppError> {
	let _one_at_a_time = end_existing_session(&app, &state, &media).await?;
	let result = state.client()?.sign_in_with_google(&token).await?;
	Ok(SignInResult::from(result))
}

#[tauri::command]
pub fn backend_ready(state: tauri::State<'_, AppState>) -> bool {
	state.client().is_ok()
}

#[tauri::command]
pub fn google_handoff_pending(app: tauri::AppHandle) -> bool {
	super::google_oauth::handoff_pending(&app)
}

#[tauri::command]
pub async fn sign_in_with_google_handoff(
	app: tauri::AppHandle,
	state: tauri::State<'_, AppState>,
	media: tauri::State<'_, MediaProxy>,
) -> Result<Option<SignInResult>, AppError> {
	let Some(token) = super::google_oauth::take_handoff(&app) else {
		return Ok(None);
	};
	let _one_at_a_time = end_existing_session(&app, &state, &media).await?;
	let result = state.client()?.sign_in_with_google(&token).await?;
	Ok(Some(SignInResult::from(result)))
}

#[tauri::command]
pub fn discard_google_handoff(app: tauri::AppHandle) {
	super::google_oauth::discard_handoff(&app);
}

#[tauri::command]
pub async fn sign_in_with_facebook(
	app: tauri::AppHandle,
	state: tauri::State<'_, AppState>,
	media: tauri::State<'_, MediaProxy>,
) -> Result<SignInResult, AppError> {
	let access_token =
		super::facebook_oauth::fetch_facebook_access_token(&app).await?;
	let _one_at_a_time = end_existing_session(&app, &state, &media).await?;
	let result = state.client()?.sign_in_with_facebook(&access_token).await?;
	Ok(SignInResult::from(result))
}

#[tauri::command]
pub async fn sign_in_with_apple(
	app: tauri::AppHandle,
	state: tauri::State<'_, AppState>,
	media: tauri::State<'_, MediaProxy>,
) -> Result<SignInResult, AppError> {
	let code = super::apple_oauth::fetch_apple_authorization_code(&app).await?;
	let _one_at_a_time = end_existing_session(&app, &state, &media).await?;
	let result = state.client()?.sign_in_with_apple(&code).await?;
	Ok(SignInResult::from(result))
}

#[tauri::command]
pub async fn refresh_session(
	state: tauri::State<'_, AppState>,
	geohash: Option<String>,
) -> Result<SignInResult, AppError> {
	let client = state.client()?;
	let result = client
		.refresh_session_at_geohash(geohash.as_deref())
		.await
		.map_err(|e| AppError::from_client_error(e, client))?;
	Ok(SignInResult::from(result))
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignedInAccount {
	pub profile_id: Option<u64>,
}

#[tauri::command]
pub async fn sign_out(
	app: tauri::AppHandle,
	state: tauri::State<'_, AppState>,
	media: tauri::State<'_, MediaProxy>,
	if_signed_in_as: Option<SignedInAccount>,
) -> Result<bool, AppError> {
	end_session(&app, &state, &media, if_signed_in_as).await
}

pub(crate) async fn end_session<R: tauri::Runtime>(
	app: &tauri::AppHandle<R>,
	state: &AppState,
	media: &MediaProxy,
	if_signed_in_as: Option<SignedInAccount>,
) -> Result<bool, AppError> {
	let _one_at_a_time = ACCOUNT.lock().await;
	let client = state.client()?;
	end_session_of(client, if_signed_in_as, || {
		release_and_forget(
			app,
			client,
			media,
			if_signed_in_as,
			Instant::now() + hidden_account::RELEASE_LIMIT,
		)
	})
	.await
}

async fn end_session_of<End, Ended>(
	client: &grindr::GrindrClient,
	if_signed_in_as: Option<SignedInAccount>,
	end: End,
) -> Result<bool, AppError>
where
	End: FnOnce() -> Ended,
	Ended: Future<Output = Result<(), AppError>>,
{
	let another_account = if_signed_in_as.is_some_and(|account| {
		another_account_signed_in(
			client.session_receiver().borrow().as_ref(),
			account.profile_id,
		)
	});
	if another_account {
		return Ok(false);
	}
	end().await?;
	Ok(true)
}

async fn end_existing_session<R: tauri::Runtime>(
	app: &tauri::AppHandle<R>,
	state: &AppState,
	media: &MediaProxy,
) -> Result<AccountChange, AppError> {
	let one_at_a_time = ACCOUNT.lock().await;
	let client = state.client()?;
	hidden_account::end_hidden_session(app, client, |deadline| {
		release_and_forget(app, client, media, None, deadline)
	})
	.await?;
	Ok(one_at_a_time)
}

async fn release_and_forget<R: tauri::Runtime>(
	app: &tauri::AppHandle<R>,
	client: &grindr::GrindrClient,
	media: &MediaProxy,
	account: Option<SignedInAccount>,
	deadline: Instant,
) -> Result<(), AppError> {
	let ended = account
		.and_then(|account| account.profile_id)
		.map(|profile_id| profile_id.to_string());
	forgotten_once_released(
		super::push::release_account(app, ended.as_deref(), deadline),
		forget_session(app, client, media),
	)
	.await
}

async fn forgotten_once_released<Release>(
	release: impl Future<Output = Release>,
	forget: impl Future<Output = Result<(), AppError>>,
) -> Result<(), AppError> {
	let _released = release.await;
	forget.await
}

async fn forget_session<R: tauri::Runtime>(
	app: &tauri::AppHandle<R>,
	client: &grindr::GrindrClient,
	media: &MediaProxy,
) -> Result<(), AppError> {
	forget_account(client, media, &app.state::<VoiceRecorder>()).await?;
	super::facebook_oauth::forget_sign_in_profile(app).await;
	super::apple_oauth::forget_sign_in_profile(app).await;
	crate::upload::staged::discard_all(app);
	Ok(())
}

pub(crate) async fn forget_account(
	client: &grindr::GrindrClient,
	media: &MediaProxy,
	voice: &VoiceRecorder,
) -> Result<(), AppError> {
	voice.end_all(EndReason::SignedOut);
	remember_sign_out();
	client.sign_out().await;
	AuthStorage::delete_credentials();
	SigningKeyStorage::delete();
	media.forget_everything().await;

	let new_device = replacement_device(client).await;
	if let Err(e) = DeviceStorage::save(&new_device) {
		tracing::error!(
			"[auth] could not persist rotated device info on sign out: {e}"
		);
		DeviceStorage::delete();
	}
	client.rotate_device(new_device).await?;

	Ok(())
}

#[tauri::command]
pub async fn recaptcha_first_party_enabled(
	state: tauri::State<'_, AppState>,
) -> Result<bool, AppError> {
	state
		.client()?
		.recaptcha_first_party_enabled()
		.await
		.map_err(Into::into)
}

#[tauri::command]
pub async fn account_restriction(
	state: tauri::State<'_, AppState>,
) -> Result<Option<Restriction>, AppError> {
	let Ok(client) = state.client() else {
		return Ok(None);
	};
	Ok(client
		.session_receiver()
		.borrow()
		.as_ref()
		.and_then(|s| s.token.as_ref()?.restriction.clone())
		.map(Restriction::from))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FeatureFlagClaims {
	#[serde(default)]
	feature_flags: Vec<String>,
}

fn feature_flags_of(session_id: &str) -> Vec<String> {
	session_id
		.split('.')
		.nth(1)
		.and_then(|payload| URL_SAFE_NO_PAD.decode(payload).ok())
		.and_then(|json| {
			serde_json::from_slice::<FeatureFlagClaims>(&json).ok()
		})
		.map(|claims| claims.feature_flags)
		.unwrap_or_default()
}

#[tauri::command]
pub async fn session_feature_flags(
	state: tauri::State<'_, AppState>,
) -> Result<Vec<String>, AppError> {
	let Ok(client) = state.client() else {
		return Ok(Vec::new());
	};
	Ok(client
		.session_receiver()
		.borrow()
		.as_ref()
		.and_then(|s| s.token.as_ref())
		.map(|token| feature_flags_of(&token.session_id))
		.unwrap_or_default())
}

#[cfg(test)]
mod tests {
	use std::sync::atomic::{AtomicBool, Ordering};

	use super::*;
	#[cfg(any(
		target_os = "linux",
		all(target_os = "macos", not(feature = "keychain"))
	))]
	use crate::voice::test_support::Rig;

	#[cfg(any(
		target_os = "linux",
		all(target_os = "macos", not(feature = "keychain"))
	))]
	#[test]
	fn ending_a_session_forgets_the_account_and_moves_to_a_new_device() {
		crate::storage::test_support::with_file_store(|_| {
			let mut old_device = grindr::DeviceInfo::generate();
			old_device.set_language("fr", "FR");
			let credentials = grindr::Credentials {
				email: "user@example.com".to_owned(),
				profile_id: Some("42".to_owned()),
				auth_token: "auth-token".to_owned(),
				kind: grindr::SessionKind::Email,
				third_party_user_id: None,
			};
			DeviceStorage::save(&old_device).unwrap();
			AuthStorage::set_credentials(&credentials).unwrap();
			SigningKeyStorage::save(
				&serde_json::from_value(serde_json::json!({
					"key": "-----BEGIN PRIVATE KEY-----",
					"user_id": "42",
				}))
				.unwrap(),
			)
			.unwrap();
			let client = grindr::GrindrClient::new(
				old_device.clone(),
				Some(grindr::Session {
					credentials,
					token: None,
				}),
			)
			.unwrap();

			let runtime = tokio::runtime::Runtime::new().unwrap();
			runtime
				.block_on(async {
					let voice = Rig::new();
					voice.record("attempt").await;

					forget_account(
						&client,
						&MediaProxy::default(),
						&voice.recorder,
					)
					.await
					.map(|()| assert!(!voice.say() && voice.wiped() == 1))
				})
				.unwrap();

			assert!(client.session_receiver().borrow().is_none());
			assert!(AuthStorage::get_credentials().unwrap().is_none());
			assert!(SigningKeyStorage::load().unwrap().is_none());
			let stored = DeviceStorage::load().unwrap().expect("a new device");
			assert_ne!(stored.device_id, old_device.device_id);
			assert_eq!(stored.accept_language, "fr-FR");
			assert_eq!(
				runtime.block_on(client.current_device()).device_id,
				stored.device_id
			);
		});
	}

	fn signed_in_as(profile_id: Option<&str>) -> grindr::GrindrClient {
		let session = profile_id.map(|profile_id| grindr::Session {
			credentials: grindr::Credentials {
				email: "user@example.com".to_owned(),
				profile_id: Some(profile_id.to_owned()),
				auth_token: "auth-token".to_owned(),
				kind: grindr::SessionKind::Email,
				third_party_user_id: None,
			},
			token: None,
		});
		grindr::GrindrClient::new(grindr::DeviceInfo::generate(), session)
			.unwrap()
	}

	async fn sign_out(
		client: &grindr::GrindrClient,
		if_signed_in_as: Option<SignedInAccount>,
	) -> (bool, bool) {
		let forgot = AtomicBool::new(false);
		let ended = {
			let forgot = &forgot;
			end_session_of(client, if_signed_in_as, move || async move {
				forgot.store(true, Ordering::SeqCst);
				client.sign_out().await;
				Ok(())
			})
			.await
			.unwrap()
		};
		(ended, forgot.into_inner())
	}

	async fn sign_out_as(
		client: &grindr::GrindrClient,
		profile_id: Option<u64>,
	) -> (bool, bool) {
		sign_out(client, Some(SignedInAccount { profile_id })).await
	}

	#[tokio::test]
	async fn a_sign_out_the_user_asked_for_ends_whatever_session_is_current() {
		for profile_id in [Some("101"), Some("202"), Some("not-a-number"), None]
		{
			let client = signed_in_as(profile_id);

			assert_eq!(sign_out(&client, None).await, (true, true));
			assert!(client.session_receiver().borrow().is_none());
		}
	}

	#[tokio::test]
	async fn a_late_sign_out_for_one_account_leaves_another_accounts_session_alone(
	) {
		let client = signed_in_as(Some("202"));

		assert_eq!(sign_out_as(&client, Some(101)).await, (false, false));
		assert!(client.session_receiver().borrow().is_some());
	}

	#[tokio::test]
	async fn a_sign_out_ends_the_session_of_the_account_it_names() {
		let client = signed_in_as(Some("101"));

		assert_eq!(sign_out_as(&client, Some(101)).await, (true, true));
		assert!(client.session_receiver().borrow().is_none());
	}

	#[tokio::test]
	async fn a_sign_out_after_the_session_already_ended_still_forgets_the_account(
	) {
		assert_eq!(
			sign_out_as(&signed_in_as(None), Some(101)).await,
			(true, true)
		);
		assert_eq!(sign_out_as(&signed_in_as(None), None).await, (true, true));
	}

	#[tokio::test]
	async fn a_sign_out_naming_no_account_ends_only_a_session_without_a_numeric_profile(
	) {
		assert_eq!(
			sign_out_as(&signed_in_as(Some("not-a-number")), None).await,
			(true, true)
		);
		assert_eq!(
			sign_out_as(&signed_in_as(Some("202")), None).await,
			(false, false)
		);
		assert_eq!(
			sign_out_as(&signed_in_as(Some("not-a-number")), Some(101)).await,
			(false, false)
		);
	}

	fn app_signed_in_as(
		profile_id: Option<&str>,
	) -> tauri::App<tauri::test::MockRuntime> {
		let state = AppState {
			client: std::sync::OnceLock::new(),
		};
		assert!(state.client.set(signed_in_as(profile_id)).is_ok());
		tauri::test::mock_builder()
			.manage(state)
			.manage(MediaProxy::default())
			.manage(hidden_account::HiddenAccountRequests::default())
			.manage(crate::api::push::helper::Releases::default())
			.manage(Rig::new().recorder.clone())
			.build(tauri::test::mock_context(tauri::test::noop_assets()))
			.expect("mock app")
	}

	fn released(
		app: &tauri::App<tauri::test::MockRuntime>,
	) -> Vec<Option<String>> {
		use tauri::Manager;
		app.state::<crate::api::push::helper::Releases>().accounts()
	}

	async fn end_session_in(
		app: &tauri::App<tauri::test::MockRuntime>,
		if_signed_in_as: Option<SignedInAccount>,
	) -> Result<bool, AppError> {
		use tauri::Manager;
		end_session(
			app.handle(),
			&app.state::<AppState>(),
			&app.state::<MediaProxy>(),
			if_signed_in_as,
		)
		.await
	}

	#[tokio::test]
	async fn a_late_sign_out_of_one_account_releases_nothing_of_the_next_one() {
		for named in [Some(101), None] {
			let app = app_signed_in_as(Some("202"));
			let account = SignedInAccount { profile_id: named };

			let ended = end_session_in(&app, Some(account)).await;

			assert!(matches!(ended, Ok(false)));
			assert!(released(&app).is_empty());
		}
	}

	#[cfg(any(
		target_os = "linux",
		all(target_os = "macos", not(feature = "keychain"))
	))]
	#[test]
	fn a_sign_out_releases_the_account_it_names_and_any_other_the_current_one()
	{
		crate::storage::test_support::with_file_store(|_| {
			let runtime = tokio::runtime::Runtime::new().unwrap();
			for (signed_in, named, expected) in [
				(Some("101"), Some(Some(101)), Some("101")),
				(None, Some(Some(101)), Some("101")),
				(None, Some(None), None),
				(Some("101"), None, None),
			] {
				runtime.block_on(async {
					let app = app_signed_in_as(signed_in);
					let account =
						named.map(|profile_id| SignedInAccount { profile_id });

					end_session_in(&app, account).await.unwrap();

					assert_eq!(released(&app), [expected.map(str::to_owned)]);
				});
			}
		});
	}

	#[cfg(any(
		target_os = "linux",
		all(target_os = "macos", not(feature = "keychain"))
	))]
	#[test]
	fn a_sign_out_gives_the_release_twenty_seconds() {
		use tauri::Manager;
		crate::storage::test_support::with_file_store(|_| {
			let runtime = tokio::runtime::Builder::new_current_thread()
				.enable_all()
				.start_paused(true)
				.build()
				.unwrap();
			for named in [None, Some(Some(101))] {
				runtime.block_on(async {
					let app = app_signed_in_as(Some("101"));
					let account =
						named.map(|profile_id| SignedInAccount { profile_id });
					let started = Instant::now();

					end_session_in(&app, account).await.unwrap();

					let releases =
						app.state::<crate::api::push::helper::Releases>();
					assert_eq!(
						releases.deadlines(),
						[started + std::time::Duration::from_secs(20)]
					);
				});
			}
		});
	}

	#[cfg(any(
		target_os = "linux",
		all(target_os = "macos", not(feature = "keychain"))
	))]
	#[test]
	fn a_sign_in_over_a_hidden_session_releases_it_within_its_own_deadline() {
		use tauri::{Listener, Manager};
		crate::storage::test_support::with_file_store(|_| {
			let runtime = tokio::runtime::Builder::new_current_thread()
				.enable_all()
				.start_paused(true)
				.build()
				.unwrap();
			runtime.block_on(async {
				let app = app_signed_in_as(Some("101"));
				let handle = app.handle().clone();
				app.listen("auth:release-hidden-account", move |event| {
					let request: serde_json::Value =
						serde_json::from_str(event.payload()).unwrap();
					let id = request["id"].as_u64().unwrap();
					let handle = handle.clone();
					tokio::spawn(async move {
						tokio::time::sleep(std::time::Duration::from_secs(12))
							.await;
						hidden_account::hidden_account_released(
							handle.state(),
							id,
						);
					});
				});
				let started = Instant::now();
				let client = app.state::<AppState>().client().unwrap().clone();
				let _account = end_existing_session(
					app.handle(),
					&app.state::<AppState>(),
					&app.state::<MediaProxy>(),
				)
				.await
				.unwrap();

				let releases =
					app.state::<crate::api::push::helper::Releases>();
				assert_eq!(releases.accounts(), [None]);
				assert_eq!(
					releases.deadlines(),
					[started + std::time::Duration::from_secs(15)]
				);
				assert!(client.session_receiver().borrow().is_none());
			});
		});
	}

	struct Held<'a>(&'a std::sync::Mutex<Vec<&'static str>>);

	impl Drop for Held<'_> {
		fn drop(&mut self) {
			self.0.lock().unwrap().push("release ended");
		}
	}

	#[tokio::test]
	async fn the_release_lasts_until_the_session_is_forgotten_or_failed_to_be()
	{
		for fails in [false, true] {
			let seen = std::sync::Mutex::new(Vec::new());
			let forgotten = forgotten_once_released(
				async {
					seen.lock().unwrap().push("released");
					Held(&seen)
				},
				async {
					tokio::task::yield_now().await;
					seen.lock().unwrap().push("forgotten");
					if fails {
						return Err(AppError::Http("no device".to_owned()));
					}
					Ok(())
				},
			)
			.await;
			assert_eq!(forgotten.is_err(), fails);
			assert_eq!(
				seen.into_inner().unwrap(),
				["released", "forgotten", "release ended"]
			);
		}
	}

	#[test]
	fn simulated_age_restriction_maps_to_frontend_shape() {
		let restriction: grindr::Restriction = serde_json::from_str(
			r#"{"AgeVerification":{"region":"Uk","reason":"UK_VERIFICATION_REQUIRED"}}"#,
		)
		.unwrap();

		let mapped = Restriction::from(restriction);
		let json = serde_json::to_value(&mapped).unwrap();
		assert_eq!(json["kind"], "ageVerification");
		assert_eq!(json["region"], "uk");
		assert_eq!(json["reason"], "UK_VERIFICATION_REQUIRED");
	}

	#[test]
	fn a_timed_ban_passes_its_end_time_and_sub_reason_to_the_frontend() {
		let restriction: grindr::Restriction =
			serde_json::from_value(serde_json::json!({ "TimedBan": {
				"expiryTime": 1_792_000_000_000_i64,
				"reason": "Scam / Spam",
				"subReason": "PROFILE_SPAM",
				"isAutomated": true,
			}}))
			.unwrap();

		let json =
			serde_json::to_value(Restriction::from(restriction)).unwrap();

		assert_eq!(json["kind"], "timedBan");
		assert_eq!(json["reason"], "Scam / Spam");
		assert_eq!(json["subReason"], "PROFILE_SPAM");
		assert_eq!(json["endsAt"], 1_792_000_000_000_i64);
	}

	fn jwt_with_payload(payload: serde_json::Value) -> String {
		format!(
			"{}.{}.signature",
			URL_SAFE_NO_PAD.encode(r#"{"alg":"HS256"}"#),
			URL_SAFE_NO_PAD.encode(payload.to_string()),
		)
	}

	#[test]
	fn feature_flags_come_from_the_session_jwt() {
		let token = jwt_with_payload(serde_json::json!({
			"exp": 1,
			"featureFlags": ["edge-boost", "gender-filter"],
		}));
		assert_eq!(feature_flags_of(&token), ["edge-boost", "gender-filter"]);
	}

	#[test]
	fn an_unreadable_session_jwt_has_no_feature_flags() {
		assert!(feature_flags_of("sid").is_empty());
		assert!(feature_flags_of("a.%%%.c").is_empty());
		assert!(feature_flags_of(&jwt_with_payload(
			serde_json::json!({ "exp": 1 })
		))
		.is_empty());
	}
}
