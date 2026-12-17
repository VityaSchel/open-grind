use std::collections::BTreeMap;
use std::sync::Arc;

use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder};
use tokio::sync::oneshot;

use crate::api::oauth::user_agent::MAC_SAFARI;
use crate::api::oauth::{
	await_sign_in, is_allowed_target, new_nonce, without_secrets, SignInWait,
};
use crate::error::AppError;
use crate::native_strings::NativeText;

use super::GoogleOauthBridge;

/// Grindr Web's sign-in, asked of Google directly, as the Grindr Google OAuth
/// extension does; the extension is the one copy of these settings and of the
/// script that catches the token.
const AUTHORIZE_SETTINGS: &str = include_str!(
	"../../../vendor/grindr-google-oauth-webextension/shared/google-authorize.json"
);
const GOOGLE_RELAY: &str = include_str!(
	"../../../vendor/grindr-google-oauth-webextension/shared/google-relay.js"
);
const RESULT_HOST: &str = "web.grindr.com";
const RESULT_PATH: &str = "/__open_grind_oauth__";
const WINDOW_LABEL: &str = "google-oauth";

#[cfg(desktop)]
const WINDOW_INNER_SIZE: (f64, f64) = (800.0, 500.0);
#[cfg(target_os = "ios")]
const WINDOW_INNER_SIZE: (f64, f64) = (500.0, 720.0);

const OAUTH_INIT: &str = include_str!("oauth_init.js");

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct AuthorizeSettings {
	endpoint: String,
	redirect_uri: String,
	request_id_digits: u32,
	params: BTreeMap<String, String>,
}

fn authorize_settings() -> Result<AuthorizeSettings, AppError> {
	serde_json::from_str(AUTHORIZE_SETTINGS).map_err(|e| {
		AppError::Http(format!("invalid Google sign-in settings: {e}"))
	})
}

fn authorize_url(
	settings: &AuthorizeSettings,
	request_id: u32,
) -> Result<Url, AppError> {
	let redirect_uri = format!("{}{request_id}", settings.redirect_uri);
	let params = settings
		.params
		.iter()
		.map(|(name, value)| (name.as_str(), value.as_str()))
		.chain([("redirect_uri", redirect_uri.as_str())]);
	Url::parse_with_params(&settings.endpoint, params)
		.map_err(|e| AppError::Http(format!("invalid authorize URL: {e}")))
}

fn sign_in_url() -> Result<Url, AppError> {
	let settings = authorize_settings()?;
	authorize_url(&settings, new_request_id(settings.request_id_digits))
}

/// Google refuses a relay request id of any other length than its own script sends.
fn new_request_id(digits: u32) -> u32 {
	let floor = 10u32.pow(digits.saturating_sub(1));
	let mut bytes = [0u8; 4];
	getrandom::fill(&mut bytes).expect("system randomness unavailable");
	floor + u32::from_le_bytes(bytes) % (9 * floor)
}

fn init_script(nonce: &str) -> String {
	let config = serde_json::json!({ "nonce": nonce });
	format!("{GOOGLE_RELAY}\n({OAUTH_INIT})({config});")
}

fn is_result_url(url: &Url) -> bool {
	url.host_str() == Some(RESULT_HOST) && url.path() == RESULT_PATH
}

fn result_from_query(url: &Url, nonce: &str) -> Option<Result<String, String>> {
	let mut nonce_matched = false;
	let mut result = None;
	for (key, value) in url.query_pairs() {
		match key.as_ref() {
			"nonce" => nonce_matched = value == nonce,
			"token" => result = Some(Ok(value.into_owned())),
			"error" => result = Some(Err(value.into_owned())),
			_ => {}
		}
	}
	nonce_matched.then_some(result).flatten()
}

pub async fn fetch_access_token(
	app: &AppHandle,
	bridge: Arc<GoogleOauthBridge>,
) -> Result<String, AppError> {
	let rx = bridge.begin()?;
	run_flow(app, &bridge, rx).await.inspect_err(|_| {
		bridge.abort();
	})
}

async fn run_flow(
	app: &AppHandle,
	bridge: &Arc<GoogleOauthBridge>,
	rx: oneshot::Receiver<Result<String, String>>,
) -> Result<String, AppError> {
	if let Some(existing) = app.get_webview_window(WINDOW_LABEL) {
		let _ = existing.close();
	}

	let nonce = new_nonce();
	let url = sign_in_url()?;
	let (window_width, window_height) = WINDOW_INNER_SIZE;
	let bridge_for_nav = bridge.clone();
	let nonce_for_nav = nonce.clone();

	let builder =
		WebviewWindowBuilder::new(app, WINDOW_LABEL, WebviewUrl::External(url))
			.inner_size(window_width, window_height)
			.user_agent(MAC_SAFARI)
			.initialization_script(init_script(&nonce))
			.incognito(true)
			.general_autofill_enabled(false)
			.on_navigation(move |url| {
				if !is_allowed_target(url) {
					tracing::warn!(
						"[oauth] refused navigation to {}",
						without_secrets(url)
					);
					return false;
				}
				tracing::debug!(
					"[oauth] navigating to {}",
					without_secrets(url)
				);
				if !is_result_url(url) {
					return true;
				}
				if let Some(result) = result_from_query(url, &nonce_for_nav) {
					bridge_for_nav.fulfill(result);
				}
				false
			});

	#[cfg(desktop)]
	let builder = builder.title(
		crate::app_language::native_strings(app)
			.text(NativeText::GoogleSignInTitle),
	);

	#[cfg(target_os = "windows")]
	let builder =
		builder.data_directory(crate::api::oauth::oauth_data_dir(app, &nonce)?);

	#[cfg(target_os = "ios")]
	let builder = crate::api::oauth::sheet::prepare(builder);

	let window = builder.build().map_err(|e| {
		AppError::Http(format!("failed to open sign-in window: {e}"))
	})?;

	let result = await_sign_in(SignInWait {
		window: &window,
		bridge,
		answer: rx,
		#[cfg(target_os = "ios")]
		title: crate::app_language::native_strings(app)
			.text(NativeText::GoogleSignInTitle),
	})
	.await;

	let _ = window.clear_all_browsing_data();
	let _ = window.close();

	result.map_err(AppError::Auth)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn allows(url: &str) -> bool {
		is_allowed_target(&Url::parse(url).unwrap())
	}

	fn result_of(url: &str, nonce: &str) -> Option<Result<String, String>> {
		result_from_query(&Url::parse(url).unwrap(), nonce)
	}

	#[test]
	fn never_cancels_a_step_of_the_sign_in_flow() {
		for url in [
			"https://web.grindr.com/",
			"https://accounts.google.com/o/oauth2/auth",
			"https://accounts.youtube.com/accounts/SetSID",
			"https://www.google.com/recaptcha/enterprise/anchor",
			"https://ssl.gstatic.com/accounts/static/lso.js",
			"about:blank",
			"about:srcdoc",
		] {
			assert!(allows(url), "{url} is part of the flow and must load");
		}
	}

	#[test]
	fn a_page_in_the_window_cannot_open_the_media_proxy() {
		for url in [
			"ogmedia://localhost/iaHR0cHM6Ly9kMS5jbG91ZGZyb250Lm5ldC9h",
			"http://ogmedia.localhost/iaHR0cHM6Ly9kMS5jbG91ZGZyb250Lm5ldC9h",
		] {
			assert!(
				!allows(url),
				"{url} must never load in the sign-in window"
			);
		}
	}

	#[test]
	fn accepts_a_result_carrying_the_matching_nonce() {
		let result = result_of(
			"https://web.grindr.com/__open_grind_oauth__?nonce=abc&token=t0ken",
			"abc",
		);
		assert_eq!(result, Some(Ok("t0ken".to_string())));
	}

	#[test]
	fn rejects_a_result_whose_nonce_is_wrong_or_absent() {
		for url in [
			"https://web.grindr.com/__open_grind_oauth__?nonce=nope&token=t0ken",
			"https://web.grindr.com/__open_grind_oauth__?token=t0ken",
			"https://web.grindr.com/__open_grind_oauth__?nonce=&token=t0ken",
			"https://web.grindr.com/__open_grind_oauth__?error=denied",
		] {
			assert_eq!(result_of(url, "abc"), None, "{url} must be ignored");
		}
	}

	#[test]
	fn a_nonce_is_unpredictable_and_url_safe() {
		let (a, b) = (new_nonce(), new_nonce());
		assert_ne!(a, b);
		assert!(a
			.chars()
			.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
		assert!(a.len() >= 32);
	}

	#[test]
	fn the_sign_in_starts_at_google_for_grindr_web() {
		let settings = authorize_settings().unwrap();
		let url = authorize_url(&settings, 123_456).unwrap();
		assert_eq!(url.host_str(), Some("accounts.google.com"));
		let field = |name: &str| {
			url.query_pairs()
				.find(|(key, _)| key == name)
				.map(|(_, value)| value.into_owned())
		};
		assert_eq!(
			field("client_id").as_deref(),
			Some("1036042917246-htcnf9mm3qnis86l47ngp0a9ncqsll7j.apps.googleusercontent.com")
		);
		assert_eq!(field("response_type").as_deref(), Some("token"));
		assert_eq!(
			field("redirect_uri").as_deref(),
			Some("storagerelay://https/web.grindr.com?id=auth123456")
		);
	}

	#[test]
	fn request_ids_have_as_many_digits_as_google_expects() {
		let digits = authorize_settings().unwrap().request_id_digits;
		for _ in 0..200 {
			let id = new_request_id(digits).to_string();
			assert_eq!(id.len(), digits as usize, "{id}");
		}
	}

	#[test]
	fn the_injected_script_carries_the_extension_relay_before_the_glue() {
		let script = init_script("abc");
		let relay = script.find("__grindrGoogleRelay = Object.freeze").unwrap();
		let glue = script.find("config.nonce").unwrap();
		assert!(relay < glue);
		assert!(script.ends_with(r#"({"nonce":"abc"});"#));
	}

	#[test]
	fn a_logged_url_keeps_no_token_or_nonce() {
		let logged = without_secrets(
			&Url::parse(
				"https://web.grindr.com/__open_grind_oauth__?nonce=abc&token=t0ken#frag",
			)
			.unwrap(),
		);
		assert_eq!(logged, "https://web.grindr.com/__open_grind_oauth__");
	}

	#[test]
	fn identifies_only_the_result_path() {
		let is_result = |u: &str| is_result_url(&Url::parse(u).unwrap());
		assert!(is_result("https://web.grindr.com/__open_grind_oauth__?x=1"));
		assert!(!is_result("https://web.grindr.com/"));
		assert!(!is_result(
			"https://accounts.google.com/__open_grind_oauth__"
		));
	}
}
