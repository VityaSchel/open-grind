import { playReviewerSignedIn } from "#lib/platform/play-review.ts";

export const CHILD_SAFETY_CONTACT = "admin@opengrind.org";
export const CHILD_SAFETY_STANDARDS = "https://opengrind.org/child-safety";

const ROUTES_WITH_INLINE_REPORT: ReadonlySet<string | null> = new Set([
	"/(protected)/(navbar)/profile/[profileId]",
	"/(protected)/chat/[conversationId]",
]);

// Everyone can report from the profile and message menus; Google Play's reviewers get it at a glance
export function childSafetyReportShown(): boolean {
	return playReviewerSignedIn();
}

export function childSafetyBarShown({
	routeId,
}: {
	routeId: string | null;
}): boolean {
	return playReviewerSignedIn() && !ROUTES_WITH_INLINE_REPORT.has(routeId);
}
