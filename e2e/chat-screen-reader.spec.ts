import { expect, type Page, test } from "@playwright/test";

import {
	DEMO_CONVERSATION,
	DEMO_CONVERSATION_ID,
	emitMessageSent,
	FIRST_ROUTE_COMPILE_MS,
	installEventInjection,
	installTauriShim,
	MESSAGE_ROW,
} from "./support/app";

const PEER = 100001;
const INCOMING = "Announce me";

async function openChat(page: Page): Promise<void> {
	await installTauriShim(page, { platform: "android" });
	await installEventInjection(page);
	await page.goto(DEMO_CONVERSATION);
	await page
		.locator(MESSAGE_ROW)
		.first()
		.waitFor({ timeout: FIRST_ROUTE_COMPILE_MS });
}

test("every message says who sent it", async ({ page }) => {
	await openChat(page);

	const actions = page.getByRole("button", { name: "Message actions" });
	const rows = await page.locator(MESSAGE_ROW).count();

	expect(rows).toBeGreaterThan(1);
	for (let index = 0; index < rows; index++) {
		await expect(actions.nth(index)).toHaveAccessibleDescription(
			/^(?:James|You)\b/,
		);
	}
});

test("an incoming message is announced once and then forgotten", async ({
	page,
}) => {
	await openChat(page);
	const announcements = page.locator('[data-slot="message-announcements"]');
	await expect(announcements).toBeEmpty();

	await emitMessageSent(page, {
		type: "Text",
		body: { text: INCOMING },
		messageId: "announced",
		conversationId: DEMO_CONVERSATION_ID,
		senderId: PEER,
		timestamp: Date.now() + 60_000,
		unsent: false,
		reactions: [],
		replyToMessage: null,
	});

	await expect(announcements).toHaveText(`James ${INCOMING}`);
	await expect(
		page.locator(MESSAGE_ROW).filter({ hasText: INCOMING }),
	).toHaveCount(1);
	await expect(announcements).toBeEmpty();
});
