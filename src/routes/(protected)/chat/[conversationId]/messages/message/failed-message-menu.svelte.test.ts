// @vitest-environment jsdom

import { cleanup, render, within } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

vi.mock("#lib/haptics.ts", () => ({
	hapticsAvailable: () => true,
	playHaptic: vi.fn(),
}));

import { apiResponseMessageSchema } from "#lib/model/messaging/messages.ts";
import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import Message from "./Message.svelte";

class UnseenIntersections {
	observe() {}
	disconnect() {}
}

beforeEach(() => {
	runningOn("windows");
	vi.stubGlobal("IntersectionObserver", UnseenIntersections);
});

afterEach(() => {
	cleanup();
	vi.unstubAllGlobals();
	resetPlatform();
});

async function menuOf(props: {
	status: "error";
	onRetry?: () => void;
	onCopyError?: () => void;
}): Promise<HTMLDialogElement> {
	const { container } = render(Message, {
		props: {
			message: apiResponseMessageSchema.parse({
				messageId: "pending-1",
				conversationId: "100001:100002",
				senderId: 100001,
				timestamp: Date.UTC(2026, 0, 1),
				type: "Text",
				body: { text: "hello there" },
				replyToMessage: null,
			}),
			isOut: true,
			isRead: null,
			indexInStack: 0,
			stackLength: 1,
			...props,
		},
	});
	const row = container.querySelector<HTMLElement>(
		'[data-slot="message"] [role="article"]',
	);
	if (row === null) throw new Error("Missing message row");
	within(row).getByRole("button", { name: "Message actions" }).click();
	await tick();
	const dialog = document.querySelector("dialog");
	if (dialog === null) throw new Error("Missing message menu");
	return dialog;
}

it("offers to try again a message that could not be sent", async () => {
	const onRetry = vi.fn();
	const menu = await menuOf({ status: "error", onRetry });

	within(menu).getByRole("menuitem", { name: "Try again" }).click();

	expect(onRetry).toHaveBeenCalledOnce();
});

it("offers no other try when the message cannot be sent again", async () => {
	const menu = await menuOf({ status: "error", onCopyError: vi.fn() });

	expect(
		within(menu).queryByRole("menuitem", { name: "Try again" }),
	).toBeNull();
});
