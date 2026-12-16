import type { Page } from "@playwright/test";

import type { Scene } from ".";
import { openConversation } from "./chat-drive";
import { PREVIEWS_INBOX, QUOTES_ID } from "./chat-fixtures";
import { press } from "./press";
import { openProfile, OTHER_ID } from "./profile-drive";
import { visit } from "./visit";

const BUTTON = "Report child safety concern";
const DIALOG = '[role="dialog"]';

function childSafetyButton(page: Page) {
	return page.getByRole("button", { name: BUTTON }).first();
}

async function openFromButton(page: Page): Promise<void> {
	await press(childSafetyButton(page));
	await page.locator(DIALOG).waitFor();
}

export const childSafetyReports: Scene = {
	platform: "phone",
	demo: { playBuild: true, inbox: PREVIEWS_INBOX },
	views: [
		{
			id: "profile/child-safety-play",
			drive: async (page) => {
				await openProfile({ page, profileId: OTHER_ID });
				await childSafetyButton(page).waitFor();
			},
		},
		{
			id: "profile/child-safety-report-play",
			screen: "profile/child-safety-play",
			survivesLocaleSwitch: false,
			drive: openFromButton,
		},
		{
			id: "chat/conversation/child-safety-play",
			drive: async (page) => {
				await openConversation({ page, withId: QUOTES_ID });
				await childSafetyButton(page).waitFor();
			},
		},
		{
			id: "chat/conversation/child-safety-report-play",
			screen: "chat/conversation/child-safety-play",
			survivesLocaleSwitch: false,
			drive: openFromButton,
		},
		{
			id: "me/child-safety-play",
			drive: (page) =>
				visit({
					page,
					path: "/settings",
					ready: childSafetyButton(page),
				}),
		},
		{
			id: "me/child-safety-guide-play",
			screen: "me/child-safety-play",
			survivesLocaleSwitch: false,
			drive: openFromButton,
		},
	],
};
