// @vitest-environment jsdom

import { cleanup, render, screen } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { Drafts } from "#lib/chat/drafts.svelte.ts";
import { restoreCountFormatter } from "#lib/i18n/fixtures/count-formatter.ts";
import { setCountFormatter } from "#lib/i18n/index.ts";

const { conversations, currentPage, playHapticMock } = vi.hoisted(() => ({
	conversations: { drafts: null as Drafts | null },
	currentPage: { params: {} },
	playHapticMock: vi.fn(),
}));

vi.mock("$app/state", () => ({ page: currentPage }));
vi.mock("#lib/chat/conversations-context.svelte.ts", () => ({
	getConversations: () => conversations,
}));
vi.mock("#lib/haptics.ts", () => ({ playHaptic: playHapticMock }));

import { applyBackGestureHandler } from "#lib/platform/android-system-back.ts";
import { contextMenuEvent } from "#lib/test/context-menu.ts";
import { useHoldClock } from "#lib/test/long-press.ts";
import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import { pointerEvent } from "#lib/test/pointer.ts";
import { untranslatableTexts } from "#lib/test/untranslatable.ts";
import { LONG_PRESS_DURATION_MS } from "#lib/util/long-press.ts";
import type { Conversation as ConversationType } from "#lib/model/messaging/conversations.ts";
import Conversation from "./Conversation.svelte";

const DESCRIPTION = '[data-slot="item-description"]';
const DRAFT_PREFIX = '[data-slot="conversation-draft-prefix"]';
const UNREAD_BADGE = '[data-slot="badge"]';
const MENU_TRIGGER = '[data-slot="context-menu-trigger"]';
const CONVERSATION_ID = "a:1";
const BITS_HOLD_MS = 750;

let drafts: Drafts;

beforeEach(() => {
	runningOn("android");
});

afterEach(resetPlatform);

function conversation(
	preview: ConversationType["data"]["preview"],
	unreadCount = 0,
): ConversationType {
	return {
		type: "full_conversation_v1",
		data: {
			conversationId: CONVERSATION_ID,
			name: "Someone",
			participants: [
				{
					profileId: 2,
					primaryMediaHash: null,
					lastOnline: null,
					onlineUntil: null,
					distanceMetres: null,
					position: null,
					isInAList: false,
					hasDatingPotential: false,
				},
			],
			lastActivityTimestamp: 1_000_000,
			unreadCount,
			preview,
			muted: false,
			pinned: false,
			favorite: false,
			rightNow: "NOT_ACTIVE",
			onlineUntil: null,
			hasUnreadThrob: false,
		},
	};
}

function textPreview(text: string): ConversationType["data"]["preview"] {
	return {
		type: "Text",
		text,
		albumId: null,
		imageHash: null,
		lat: null,
		lon: null,
		duration: null,
		photoContentReply: null,
	};
}

function renderRow(
	preview: ConversationType["data"]["preview"],
	unreadCount = 0,
) {
	return render(Conversation, {
		props: {
			conversation: conversation(preview, unreadCount),
			onEnterSelection: () => {},
		},
	});
}

function descriptionClass(container: HTMLElement): string {
	return container.querySelector(DESCRIPTION)?.className ?? "";
}

function untranslatablePreview(container: HTMLElement): string[] {
	const description = container.querySelector(DESCRIPTION);
	if (description === null) throw new Error("Missing preview line");
	return untranslatableTexts(description);
}

function previewLine(container: HTMLElement): string {
	const text = container.querySelector(DESCRIPTION)?.textContent ?? "";
	return text.replaceAll("\u00a0", " ").trim();
}

describe("Conversation preview line", () => {
	beforeEach(() => {
		drafts = new Drafts();
		conversations.drafts = drafts;
	});

	afterEach(cleanup);

	it("shows the last message when there is no draft", () => {
		const { container } = renderRow(textPreview("hello there"));

		expect(previewLine(container)).toBe("hello there");
	});

	it("replaces the preview with the draft, one space after the prefix", () => {
		drafts.save({ conversationId: CONVERSATION_ID, text: "see you at" });
		const { container } = renderRow(textPreview("hello there"));

		expect(previewLine(container)).toBe("Draft: see you at");
	});

	it("joins the prefix to the draft with a non-breaking space", () => {
		drafts.save({ conversationId: CONVERSATION_ID, text: "see you at" });
		const { container } = renderRow(textPreview("hello there"));

		expect(container.querySelector(DESCRIPTION)?.textContent).toBe(
			"Draft:\u00a0see you at",
		);
	});

	it("carries the prefix as its own element inside the preview line", () => {
		drafts.save({ conversationId: CONVERSATION_ID, text: "see you at" });
		const { container } = renderRow(textPreview("hello there"));

		expect(
			container
				.querySelector(`${DESCRIPTION} ${DRAFT_PREFIX}`)
				?.textContent?.trim(),
		).toBe("Draft:");
	});

	it("shows the draft even when no preview can be rendered", () => {
		drafts.save({ conversationId: CONVERSATION_ID, text: "see you at" });
		const { container } = renderRow(null);

		expect(previewLine(container)).toBe("Draft: see you at");
	});

	it("falls back to the unavailable notice with neither draft nor preview", () => {
		const { container } = renderRow(null);

		expect(previewLine(container)).toBe("Preview not available");
	});

	it("follows the draft as it is saved and cleared", async () => {
		const { container } = renderRow(textPreview("hello there"));

		drafts.save({ conversationId: CONVERSATION_ID, text: "typing" });
		await tick();
		expect(previewLine(container)).toBe("Draft: typing");

		drafts.save({ conversationId: CONVERSATION_ID, text: "" });
		await tick();
		expect(previewLine(container)).toBe("hello there");
	});

	it("emphasizes an unread message but never the user's own draft", () => {
		const { container: unread } = renderRow(
			textPreview("can't make it"),
			1,
		);

		expect(descriptionClass(unread)).toContain("text-white");
		cleanup();

		drafts.save({ conversationId: CONVERSATION_ID, text: "see you at" });
		const { container: drafted } = renderRow(
			textPreview("can't make it"),
			1,
		);

		expect(descriptionClass(drafted)).not.toContain("text-white");
	});

	it("keeps message words out of page translation but not a type label", () => {
		const { container: text } = renderRow(textPreview("hello there"));

		expect(untranslatablePreview(text)).toEqual(["hello there"]);
		cleanup();

		const { container: photo } = renderRow({
			...textPreview("hello there"),
			type: "Image",
			text: null,
			imageHash: "abc",
		});

		expect(previewLine(photo)).toBe("Photo");
		expect(untranslatablePreview(photo)).toEqual([]);
		cleanup();

		const { container: missing } = renderRow(null);

		expect(untranslatablePreview(missing)).toEqual([]);
	});

	it("keeps the draft out of page translation but not its prefix", () => {
		drafts.save({ conversationId: CONVERSATION_ID, text: "see you at" });
		const { container } = renderRow(textPreview("hello there"));

		expect(untranslatablePreview(container)).toEqual(["see you at"]);
	});

	it("ignores a draft belonging to another conversation", () => {
		drafts.save({ conversationId: "b:2", text: "not mine" });
		const { container } = renderRow(textPreview("hello there"));

		expect(previewLine(container)).toBe("hello there");
	});
});

describe("Conversation unread badge", () => {
	beforeEach(() => {
		conversations.drafts = new Drafts();
	});

	afterEach(() => {
		cleanup();
		restoreCountFormatter();
	});

	it("says what the count counts, in the count formatter’s digits", () => {
		const bracketed = (value: number) => `[${value}]`;
		setCountFormatter(({ count }) => bracketed(count));
		const { container } = renderRow(textPreview("hello there"), 12);

		expect(container.querySelector(UNREAD_BADGE)?.textContent?.trim()).toBe(
			`${bracketed(12)} unread messages`,
		);
	});
});

describe("Conversation states for screen readers", () => {
	beforeEach(() => {
		conversations.drafts = new Drafts();
	});

	afterEach(cleanup);

	function rowLink(states: Partial<ConversationType["data"]>) {
		const base = conversation(textPreview("hi"), 1);
		render(Conversation, {
			props: {
				conversation: { ...base, data: { ...base.data, ...states } },
				onEnterSelection: () => {},
			},
		});
		return screen.getByRole("link", { name: /hi/ });
	}

	it("names a muted and pinned conversation", () => {
		const { textContent } = rowLink({ muted: true, pinned: true });

		expect(textContent).toContain("Muted");
		expect(textContent).toContain("Pinned");
		expect(textContent).toContain("1 unread message");
	});

	it("names neither on a plain conversation", () => {
		expect(rowLink({}).textContent).not.toMatch(/Muted|Pinned/);
	});
});

function renderRowWithMenu(): HTMLElement {
	const { container } = render(Conversation, {
		props: { conversation: conversation(null) },
	});
	const trigger = container.querySelector<HTMLElement>(MENU_TRIGGER);
	if (trigger === null) throw new Error("Missing context menu trigger");
	return trigger;
}

async function menuOpened(trigger: HTMLElement): Promise<boolean> {
	await tick();
	return trigger.getAttribute("data-state") === "open";
}

describe("Conversation menu haptics", () => {
	beforeEach(() => {
		conversations.drafts = new Drafts();
		playHapticMock.mockReset();
	});

	afterEach(cleanup);

	it("taps once when a touch long press opens the menu", async () => {
		const trigger = renderRowWithMenu();

		trigger.dispatchEvent(pointerEvent("pointerdown"));
		trigger.dispatchEvent(contextMenuEvent({ pointerType: "touch" }));

		expect(await menuOpened(trigger)).toBe(true);
		expect(playHapticMock).toHaveBeenCalledExactlyOnceWith("longPress");
	});

	it("taps when the menu's own hold timer opens it for a touch", async () => {
		const trigger = renderRowWithMenu();

		trigger.dispatchEvent(pointerEvent("pointerdown"));
		await new Promise((resolve) => setTimeout(resolve, BITS_HOLD_MS));

		expect(await menuOpened(trigger)).toBe(true);
		expect(playHapticMock).toHaveBeenCalledExactlyOnceWith("longPress");
	});

	it("stays quiet when a right-click opens the menu", async () => {
		const trigger = renderRowWithMenu();

		trigger.dispatchEvent(
			pointerEvent("pointerdown", { pointerType: "mouse" }),
		);
		trigger.dispatchEvent(contextMenuEvent({ pointerType: "mouse" }));

		expect(await menuOpened(trigger)).toBe(true);
		expect(playHapticMock).not.toHaveBeenCalled();
	});

	it("stays quiet when the menu key opens the menu after a touch", async () => {
		const trigger = renderRowWithMenu();

		trigger.dispatchEvent(pointerEvent("pointerdown"));
		trigger.dispatchEvent(contextMenuEvent({ pointerType: "" }));

		expect(await menuOpened(trigger)).toBe(true);
		expect(playHapticMock).not.toHaveBeenCalled();
	});
});

describe("Conversation menu back gesture", () => {
	beforeEach(() => {
		conversations.drafts = new Drafts();
		applyBackGestureHandler();
	});

	afterEach(cleanup);

	it("closes the menu on Back without letting Back leave the inbox", async () => {
		const trigger = renderRowWithMenu();
		expect(
			window.__AndroidOnBackGesture?.(),
			"a closed menu leaves Back alone",
		).toBe(true);

		trigger.dispatchEvent(pointerEvent("pointerdown"));
		trigger.dispatchEvent(contextMenuEvent({ pointerType: "touch" }));
		expect(await menuOpened(trigger)).toBe(true);

		expect(window.__AndroidOnBackGesture?.(), "the menu takes Back").toBe(
			false,
		);

		expect(await menuOpened(trigger)).toBe(false);
		expect(
			window.__AndroidOnBackGesture?.(),
			"the next Back goes on to navigation",
		).toBe(true);
	});
});

describe("Conversation menu on iOS", () => {
	useHoldClock();

	beforeEach(() => {
		runningOn("ios");
		conversations.drafts = new Drafts();
		playHapticMock.mockReset();
	});

	afterEach(cleanup);

	it("opens once a touch is held, with one haptic tap", async () => {
		const trigger = renderRowWithMenu();

		trigger.dispatchEvent(pointerEvent("pointerdown"));
		vi.advanceTimersByTime(LONG_PRESS_DURATION_MS);
		vi.useRealTimers();

		expect(await menuOpened(trigger)).toBe(true);
		expect(playHapticMock).toHaveBeenCalledExactlyOnceWith("longPress");
	});

	it("still opens when the finger drifts a little during the hold", async () => {
		const trigger = renderRowWithMenu();

		trigger.dispatchEvent(pointerEvent("pointerdown"));
		vi.advanceTimersByTime(100);
		trigger.dispatchEvent(pointerEvent("pointermove", { x: 15 }));
		vi.advanceTimersByTime(LONG_PRESS_DURATION_MS - 100);
		vi.useRealTimers();

		expect(await menuOpened(trigger)).toBe(true);
	});

	it("stays closed when the finger drifts past the hold's tolerance", async () => {
		const trigger = renderRowWithMenu();

		trigger.dispatchEvent(pointerEvent("pointerdown"));
		vi.advanceTimersByTime(100);
		trigger.dispatchEvent(pointerEvent("pointermove", { x: 23 }));
		vi.advanceTimersByTime(1000);
		vi.useRealTimers();

		expect(await menuOpened(trigger)).toBe(false);
		expect(playHapticMock).not.toHaveBeenCalled();
	});
});

describe("Conversation Right Now status", () => {
	beforeEach(() => {
		conversations.drafts = new Drafts();
	});

	afterEach(cleanup);

	it("marks a participant on Right Now next to the name", () => {
		const base = conversation(textPreview("hi"));
		const { container } = render(Conversation, {
			props: {
				conversation: {
					...base,
					data: { ...base.data, rightNow: "HOSTING" },
				},
				onEnterSelection: () => {},
			},
		});

		expect(
			container.querySelector(
				'[data-slot="item-title"] [data-slot="right-now-indicator"]',
			),
		).not.toBeNull();
	});
});
