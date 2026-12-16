import { signedInProfileIdSnapshot } from "#lib/api/current-session.ts";
import { screenshotScene } from "#lib/demo/screenshot-scene.ts";
import { isPlayBuild } from "#lib/platform/store.ts";

// The account Google Play's reviewers sign in with:
// https://git.opengrind.org/open-grind/open-grind/issues/542#issuecomment-5361
const PLAY_REVIEW_ACCOUNT_ID = 858049792;

export function playReviewerSignedIn(): boolean {
	if (__SCREENSHOTS__ && screenshotScene.playBuild) return true;
	return (
		isPlayBuild() && signedInProfileIdSnapshot() === PLAY_REVIEW_ACCOUNT_ID
	);
}
