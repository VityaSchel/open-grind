// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

vi.mock("#lib/haptics.ts", () => ({
	hapticsAvailable: () => true,
	playHaptic: vi.fn(),
}));

import { apiResponseMessageSchema } from "#lib/model/messaging/messages.ts";
import { installScreenReaderWatch } from "#lib/platform/screen-reader.svelte.ts";
import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import Message from "./Message.svelte";

const TOUCH_ONLY_ITEM = "hidden";
const onReact = vi.fn();

beforeEach(() => {
	runningOn("android");
	onReact.mockReset();
	vi.stubGlobal(
		"IntersectionObserver",
		class {
			observe() {}
			disconnect() {}
		},
	);
});

afterEach(() => {
	cleanup();
	vi.unstubAllGlobals();
	resetPlatform();
	window.__AndroidOnTalkBackChange?.(false);
	delete window.__AndroidTalkBack;
	delete window.__AndroidOnTalkBackChange;
});

async function openMenu({ talkBackOn }: { talkBackOn: boolean }) {
	window.__AndroidTalkBack = { running: () => talkBackOn };
	installScreenReaderWatch();
	render(Message, {
		props: {
			message: apiResponseMessageSchema.parse({
				messageId: "m1",
				conversationId: "100001:100002",
				senderId: 100002,
				timestamp: Date.UTC(2026, 0, 1),
				type: "Text",
				body: { text: "hello there" },
				replyToMessage: null,
			}),
			isOut: false,
			isRead: null,
			indexInStack: 0,
			stackLength: 1,
			onReact,
		},
	});
	// TalkBack presses with a whole click of its own, one that counts as a tap.
	await fireEvent.click(
		screen.getByRole("button", { name: "Message actions" }),
		{ detail: 1 },
	);
	await tick();
	return {
		fire: screen.getByRole("menuitem", { name: "React with fire" }),
		hint: screen.getByText(/Double tap to/),
	};
}

describe("reacting from the message menu", () => {
	it("is an item while TalkBack runs, since TalkBack takes the double tap", async () => {
		const { fire, hint } = await openMenu({ talkBackOn: true });

		expect(fire.classList.contains(TOUCH_ONLY_ITEM)).toBe(false);
		expect(hint.classList.contains(TOUCH_ONLY_ITEM)).toBe(true);

		fire.click();
		expect(onReact).toHaveBeenCalledExactlyOnceWith(1);
	});

	it("stays a double tap on a touch screen without TalkBack", async () => {
		const { fire, hint } = await openMenu({ talkBackOn: false });

		expect(fire.classList.contains(TOUCH_ONLY_ITEM)).toBe(true);
		expect(hint.classList.contains(TOUCH_ONLY_ITEM)).toBe(false);
	});
});
