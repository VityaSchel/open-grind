// @vitest-environment jsdom

import { cleanup, render, screen } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { apiResponseMessageSchema } from "#lib/model/messaging/messages.ts";
import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import { untranslatableTexts } from "#lib/test/untranslatable.ts";
import Message from "./Message.svelte";

const SENT_AT = new Date(2026, 9, 5, 9, 5);

function renderText({
	text,
	isOut = false,
	senderName,
	quoted,
}: {
	text: string;
	isOut?: boolean;
	senderName?: string;
	quoted?: string;
}): HTMLElement {
	render(Message, {
		props: {
			message: apiResponseMessageSchema.parse({
				messageId: "m1",
				conversationId: "100001:100002",
				senderId: isOut ? 100001 : 100002,
				timestamp: SENT_AT.getTime(),
				type: "Text",
				body: { text },
				replyToMessage:
					quoted === undefined
						? undefined
						: {
								messageId: "m0",
								senderId: 100001,
								type: "Text",
								body: { text: quoted },
							},
			}),
			isOut,
			senderName,
			isRead: null,
			indexInStack: 0,
			stackLength: 1,
			onReply: vi.fn(),
		},
	});
	return screen.getByRole("article");
}

beforeEach(() => {
	runningOn("windows");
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
});

describe("message sender for screen readers", () => {
	it("puts the sender before the words and on the actions button", () => {
		const row = renderText({ text: "hello there", senderName: "Sam" });

		expect(row.textContent).toMatch(/^\s*Sam\s+hello there/);
		expect(
			screen.getByRole("button", {
				name: "Message actions",
				description: "Sam hello there 9:05 AM",
			}),
		).toBeTruthy();
		expect(untranslatableTexts(row)).toEqual(["Sam", "hello there"]);
	});

	it.each([
		{ isOut: true, senderName: "Sam", sender: "You" },
		{ isOut: false, senderName: "", sender: "Someone" },
		{ isOut: false, senderName: undefined, sender: "Someone" },
	])(
		"calls the sender $sender when isOut is $isOut and the name is $senderName",
		({ isOut, senderName, sender }) => {
			const row = renderText({ text: "hi", isOut, senderName });

			expect(row.textContent?.trim().startsWith(sender)).toBe(true);
		},
	);

	it("sets quoted words apart from the reply", () => {
		const row = renderText({
			text: "sure",
			senderName: "Sam",
			quoted: "lunch?",
		});

		expect(row.textContent).toMatch(/Sam\s+In reply to\s+lunch\?\s+sure/);
	});
});
