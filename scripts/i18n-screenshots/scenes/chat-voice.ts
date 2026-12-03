import type { Locator, Page } from "@playwright/test";

import { TrustedTouch } from "../../../e2e/support/app";
import type { ScreenshotScene } from "../../../src/lib/demo/screenshot-scene";
import type { Scene } from ".";
import { openConversation } from "./chat-drive";
import { PREVIEWS_INBOX, QUOTES_ID } from "./chat-fixtures";
import { CONNECT_FAILED } from "./faults";
import { press } from "./press";
import { holdToast } from "./toast";

const MICROPHONE =
	'[data-slot="message-composer"] button[aria-label*="Record voice message"]';
const RECORDER = '[data-slot="voice-recorder"]';
const RECORDING_BAR = '[data-slot="voice-recording-bar"]';
const CONVERSATION = "chat/conversation/quotes";
const RECORDED_MS = 1500;

const REFUSALS = [
	{ view: "permission-blocked", reason: "permissionBlocked" },
	{ view: "no-microphone", reason: "noMicrophone" },
	{ view: "muted", reason: "muted" },
	{ view: "busy", reason: "busy" },
	{ view: "failed", reason: "failed" },
] as const;

const ENDINGS = [
	{ view: "device-lost", reason: "deviceLost" },
	{ view: "interrupted", reason: "interrupted" },
	{ view: "silenced", reason: "silenced" },
	{ view: "hidden", reason: "hidden" },
	{ view: "failed", reason: "failed" },
] as const;

async function openComposer(page: Page): Promise<Locator> {
	await openConversation({ page, withId: QUOTES_ID });
	const microphone = page.locator(MICROPHONE);
	await microphone.waitFor();
	return microphone;
}

async function tapMicrophone(page: Page): Promise<void> {
	await press(await openComposer(page));
}

async function recordLocked(page: Page): Promise<void> {
	await tapMicrophone(page);
	await page
		.locator(RECORDING_BAR)
		.getByRole("button", { name: "Cancel" })
		.waitFor();
	await page.waitForTimeout(RECORDED_MS);
}

async function recordHolding(page: Page): Promise<void> {
	const box = await (await openComposer(page)).boundingBox();
	if (box === null) throw new Error("The microphone button has no box");
	const finger = await TrustedTouch.attach(page);
	await finger.start(box.x + box.width / 2, box.y + box.height / 2);
	await page.locator(RECORDING_BAR).getByText("Slide to cancel").waitFor();
	await page.waitForTimeout(RECORDED_MS);
}

async function stopStopwatch(page: Page): Promise<void> {
	await page.evaluate(() => {
		const stoppedAt = performance.now();
		performance.now = () => stoppedAt;
	});
}

function recordingToast({
	view,
	demo,
}: {
	view: string;
	demo: Partial<ScreenshotScene>;
}): Scene {
	return {
		platform: "phone",
		demo: { inbox: PREVIEWS_INBOX, ...demo },
		views: [
			{
				id: `chat/composer/voice/${view}`,
				screen: CONVERSATION,
				survivesLocaleSwitch: false,
				drive: async (page) => {
					await tapMicrophone(page);
					await holdToast(page);
					await page.locator(RECORDER).waitFor({ state: "detached" });
				},
			},
		],
	};
}

export const voiceLocked: Scene = {
	platform: "phone",
	demo: { inbox: PREVIEWS_INBOX },
	views: [
		{
			id: "chat/composer/voice/locked",
			drive: async (page) => {
				await recordLocked(page);
				await stopStopwatch(page);
			},
		},
	],
};

export const voiceHolding: Scene = {
	platform: "phone",
	demo: { inbox: PREVIEWS_INBOX },
	views: [
		{
			id: "chat/composer/voice/holding",
			drive: async (page) => {
				await recordHolding(page);
				await stopStopwatch(page);
			},
		},
	],
};

export const voiceRefusals: Scene[] = REFUSALS.map(({ view, reason }) =>
	recordingToast({
		view: `refused/${view}`,
		demo: { methodAnswers: { voice_start: { kind: "refused", reason } } },
	}),
);

export const voiceEndings: Scene[] = ENDINGS.map(({ view, reason }) =>
	recordingToast({
		view: `ended/${view}`,
		demo: { methodAnswers: { voice_event: { type: "ended", reason } } },
	}),
);

export const voiceSendFailure: Scene = {
	platform: "phone",
	demo: {
		inbox: PREVIEWS_INBOX,
		methodFaults: [{ command: "voice_upload", error: CONNECT_FAILED }],
	},
	views: [
		{
			id: "chat/composer/voice/send-failed",
			screen: CONVERSATION,
			survivesLocaleSwitch: false,
			drive: async (page) => {
				await recordLocked(page);
				await press(page.locator(RECORDER));
				await holdToast(page);
				await page.locator(RECORDER).waitFor({ state: "detached" });
			},
		},
	],
};
