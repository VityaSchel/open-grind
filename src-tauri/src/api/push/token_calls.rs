use grindr::Method;

use super::PushToken;

const REGISTER_PATH: &str = "/v3/gcm-push-tokens";
const UNREGISTER_PATH: &str = "/v3/push-tokens/";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TokenCall {
	Register,
	Unregister,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TokenRequest {
	pub(crate) method: Method,
	pub(crate) path: String,
	pub(crate) body: Option<PushToken>,
}

impl TokenCall {
	pub(crate) fn request(self, token: &str) -> Option<TokenRequest> {
		match self {
			Self::Register => {
				PushToken::of(token).ok().map(|registration| TokenRequest {
					method: Method::POST,
					path: REGISTER_PATH.to_owned(),
					body: Some(registration),
				})
			}
			Self::Unregister => Some(TokenRequest {
				method: Method::DELETE,
				path: unregister_path(token),
				body: None,
			}),
		}
	}

	pub(crate) fn accepts(self, status: u16) -> bool {
		let succeeded = (200..300).contains(&status);
		match self {
			Self::Register => succeeded,
			Self::Unregister => succeeded || status == 404,
		}
	}
}

fn unregister_path(token: &str) -> String {
	let encoded: String = token
		.bytes()
		.map(|byte| match byte {
			b'A'..=b'Z'
			| b'a'..=b'z'
			| b'0'..=b'9'
			| b'-'
			| b'_'
			| b'.'
			| b'!'
			| b'~'
			| b'*'
			| b'\''
			| b'('
			| b')' => char::from(byte).to_string(),
			_ => format!("%{byte:02X}"),
		})
		.collect();
	format!("{UNREGISTER_PATH}{encoded}")
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_registration_succeeds_only_on_a_2xx_answer() {
		for status in [200, 201, 204, 299] {
			assert!(TokenCall::Register.accepts(status));
		}
		for status in [0, 199, 300, 400, 401, 404, 429, 500] {
			assert!(
				!TokenCall::Register.accepts(status),
				"{status} counted as registered"
			);
		}
	}

	#[test]
	fn a_token_grindr_no_longer_knows_counts_as_unregistered() {
		for status in [200, 204, 404] {
			assert!(TokenCall::Unregister.accepts(status));
		}
		for status in [0, 400, 401, 403, 429, 500, 503] {
			assert!(
				!TokenCall::Unregister.accepts(status),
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
}
