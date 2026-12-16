import { demoMeProfileId } from "./config";
import { demoSentMessage } from "./mock/conversations";
import { screenshotScene } from "./screenshot-scene";

function signedOut(): boolean {
	return __SCREENSHOTS__ && screenshotScene.signedOut;
}

export function demoCallMethod(method: string): unknown {
	switch (method) {
		case "sign_in_with_email":
		case "sign_in_with_google":
		case "sign_in_with_google_token":
		case "sign_in_with_facebook":
		case "sign_in_with_apple":
		case "refresh_session":
			return { profileId: demoMeProfileId, restriction: null };
		case "rotate_api_params":
			return { "user-agent": "demo", "l-device-info": "demo" };
		case "recaptcha_first_party_enabled":
			return false;
		case "mint_recaptcha_token":
			return "demo-recaptcha-token";
		case "current_session":
			return {
				profileId: signedOut() ? null : demoMeProfileId,
				expiresAt: null,
				stale: false,
			};
		case "account_restriction":
			return __SCREENSHOTS__ ? screenshotScene.restriction : null;
		case "storage_backend":
			return "keyring";
		case "session_feature_flags":
			return [];
		case "sign_out":
			return true;
		default:
			return null;
	}
}

export function demoSendCommand({
	type,
	payload,
}: {
	type: string;
	payload: unknown;
}): unknown {
	switch (type) {
		case "chat.v1.message.send":
			return demoSentMessage(payload);
		default:
			return null;
	}
}
