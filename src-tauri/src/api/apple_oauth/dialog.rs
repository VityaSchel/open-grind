use std::collections::HashMap;

use tauri::Url;

use crate::api::oauth::CANCELED;
use crate::error::AppError;

const AUTHORIZE_URL: &str = "https://appleid.apple.com/auth/authorize";
/// Grindr Web's identifier at Apple. Grindr's server exchanges the code, which
/// only works for this identifier and its registered redirect.
const CLIENT_ID: &str = "com.grindrguy.grindrx.signin";
const REDIRECT_URI: &str = "https://web.grindr.com/apple-login";
const REDIRECT_HOST: &str = "web.grindr.com";
const REDIRECT_PATH: &str = "/apple-login";

/// Matched verbatim by the frontend; Apple's own wording only reaches the log.
pub const DIALOG_ERROR: &str = "apple-dialog-error";
pub const UNVERIFIED: &str = "apple-unverified";

pub fn authorize_url(state: &str) -> Result<Url, AppError> {
	Url::parse_with_params(
		AUTHORIZE_URL,
		&[
			("client_id", CLIENT_ID),
			("redirect_uri", REDIRECT_URI),
			("response_type", "code"),
			("response_mode", "fragment"),
			("state", state),
		],
	)
	.map_err(|e| AppError::Http(format!("invalid authorize URL: {e}")))
}

pub fn is_redirect_url(url: &Url) -> bool {
	url.host_str() == Some(REDIRECT_HOST) && url.path() == REDIRECT_PATH
}

pub fn result_from_redirect(url: &Url, state: &str) -> Result<String, String> {
	let fields: HashMap<String, String> =
		Url::parse(&format!("x:/?{}", url.fragment().unwrap_or_default()))
			.map(|parsed| parsed.query_pairs().into_owned().collect())
			.unwrap_or_default();

	match (fields.get("error").map(String::as_str), fields.get("code")) {
		(Some("user_cancelled_authorize"), _) => Err(CANCELED.to_owned()),
		(None, Some(_))
			if fields.get("state").map(String::as_str) != Some(state) =>
		{
			Err(UNVERIFIED.to_owned())
		}
		(None, Some(code)) => Ok(code.clone()),
		(error, _) => {
			tracing::warn!(
				"[apple-oauth] Apple refused the sign-in: {error:?}"
			);
			Err(DIALOG_ERROR.to_owned())
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn result_of(fragment: &str) -> Result<String, String> {
		let url = Url::parse(&format!("{REDIRECT_URI}#{fragment}")).unwrap();
		assert!(is_redirect_url(&url));
		result_from_redirect(&url, "st4te")
	}

	#[test]
	fn asks_for_a_code_for_grindr_web() {
		let url = authorize_url("st4te").unwrap();
		let fields: HashMap<_, _> = url.query_pairs().into_owned().collect();
		assert_eq!(fields["client_id"], "com.grindrguy.grindrx.signin");
		assert_eq!(
			fields["redirect_uri"],
			"https://web.grindr.com/apple-login"
		);
		assert_eq!(fields["state"], "st4te");
		assert!(
			!fields.contains_key("scope"),
			"Apple only answers in the fragment when no scope is asked for"
		);
	}

	#[test]
	fn reads_the_code_from_the_fragment() {
		assert_eq!(result_of("state=st4te&code=c0.d%2Fe"), Ok("c0.d/e".into()));
	}

	#[test]
	fn refuses_a_code_for_another_sign_in() {
		for fragment in ["code=c0de", "state=other&code=c0de"] {
			assert_eq!(result_of(fragment), Err(UNVERIFIED.to_owned()));
		}
	}

	#[test]
	fn tells_canceling_from_a_refusal() {
		assert_eq!(
			result_of("state=st4te&error=user_cancelled_authorize"),
			Err(CANCELED.to_owned())
		);
		for fragment in ["", "error=invalid_request", "error=x&code=c0de"] {
			assert_eq!(result_of(fragment), Err(DIALOG_ERROR.to_owned()));
		}
	}

	#[test]
	fn only_the_registered_redirect_ends_the_sign_in() {
		for url in [
			"https://appleid.apple.com/apple-login",
			"https://web.grindr.com/",
		] {
			assert!(!is_redirect_url(&Url::parse(url).unwrap()));
		}
	}
}
