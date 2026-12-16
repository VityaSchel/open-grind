import { preferencesSnapshot } from "#lib/app-data/preferences.svelte.ts";
import { playReviewerSignedIn } from "#lib/platform/play-review.ts";

export const MATURE_CONTENT_SETTING_ID = "show-mature-content";

export const MATURE_CONTENT_SETTING_HREF = `/settings/app/display#${MATURE_CONTENT_SETTING_ID}`;

export function matureContentCovered(): boolean {
	return playReviewerSignedIn() && !preferencesSnapshot().showMatureContent;
}
