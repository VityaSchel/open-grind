import { playReviewerSignedIn } from "#lib/platform/play-review.ts";

export const CHILD_SAFETY_CONTACT = "admin@opengrind.org";
export const CHILD_SAFETY_STANDARDS = "https://opengrind.org/child-safety";

// Everyone can report from the profile and message menus; Google Play's reviewers get it at a glance
export function childSafetyReportShown(): boolean {
	return playReviewerSignedIn();
}
