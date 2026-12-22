// @vitest-environment jsdom

import { cleanup, render } from "@testing-library/svelte";
import { tick } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { apiResponseMessageSchema } from "#lib/model/messaging/messages.ts";
import { untranslatableTexts } from "#lib/test/untranslatable.ts";
import type { OptimisticMessage } from "../merge-messages";
import MessageAnnouncements from "./MessageAnnouncements.svelte";

const box = vi.hoisted<{ current: unknown }>(() => ({ current: null }));

vi.mock("../conversation-state.svelte", () => ({
	getConversationState: () => () => box.current,
}));

const OUR_ID = 1;
const THEIR_ID = 2;

function message({
	id,
	senderId = THEIR_ID,
	text = id,
	status = "sent",
	unsent = false,
}: {
	id: string;
	senderId?: number;
	text?: string;
	status?: OptimisticMessage["status"];
	unsent?: boolean;
}): OptimisticMessage {
	return {
		...apiResponseMessageSchema.parse({
			messageId: id,
			conversationId: "1:2",
			senderId,
			timestamp: 1_700_000_000_000,
			unsent,
			type: "Text",
			body: { text },
		}),
		status,
	};
}

function openChat(messages: OptimisticMessage[]) {
	const state = $state({
		messages,
		ourProfileId: OUR_ID,
		profile: { name: "Sam" },
	});
	box.current = state;
	const { container } = render(MessageAnnouncements);
	const region = container.querySelector<HTMLElement>("[aria-live=polite]");
	if (region === null) throw new Error("Missing live region");
	return {
		region,
		spoken: () =>
			[...region.querySelectorAll("p")].map((line) =>
				line.textContent?.trim().replaceAll(/\s+/g, " "),
			),
		async arrive(...newest: OptimisticMessage[]) {
			state.messages = [...newest, ...state.messages];
			await tick();
		},
		async startOver(...newest: OptimisticMessage[]) {
			state.messages = newest;
			await tick();
		},
		async loadOlder(...older: OptimisticMessage[]) {
			state.messages = [...state.messages, ...older];
			await tick();
		},
		async setStatus(status: OptimisticMessage["status"]) {
			state.messages[0]!.status = status;
			await tick();
		},
	};
}

beforeEach(() => {
	vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
});

afterEach(() => {
	cleanup();
	vi.useRealTimers();
});

describe("message announcements", () => {
	it("stays quiet about messages that were there when the chat opened", () => {
		expect(openChat([message({ id: "old" })]).spoken()).toEqual([]);
	});

	it("speaks incoming messages oldest first, then forgets them", async () => {
		const chat = openChat([message({ id: "old" })]);

		await chat.arrive(message({ id: "second" }), message({ id: "first" }));
		expect(chat.spoken()).toEqual(["Sam first", "Sam second"]);
		expect(untranslatableTexts(chat.region)).toEqual([
			"Sam",
			"first",
			"Sam",
			"second",
		]);

		await vi.runAllTimersAsync();
		expect(chat.spoken()).toEqual([]);
	});

	it("speaks missed messages that replace the whole list, not the history below", async () => {
		const chat = openChat([message({ id: "old" })]);

		await chat.startOver(
			message({ id: "third" }),
			message({ id: "second" }),
		);
		expect(chat.spoken()).toEqual(["Sam second", "Sam third"]);

		await vi.runAllTimersAsync();
		await chat.loadOlder(message({ id: "first" }), message({ id: "old" }));
		expect(chat.spoken()).toEqual([]);
	});

	it("speaks the first message of an empty chat", async () => {
		const chat = openChat([]);

		await chat.arrive(message({ id: "hello" }));

		expect(chat.spoken()).toEqual(["Sam hello"]);
	});

	it("stays quiet about our own messages, older history and unsent ones", async () => {
		const chat = openChat([message({ id: "old" })]);

		await chat.arrive(message({ id: "ours", senderId: OUR_ID }));
		await chat.loadOlder(message({ id: "older" }));
		await chat.arrive(message({ id: "gone", unsent: true }));

		expect(chat.spoken()).toEqual([]);
	});

	it("says each time a message could not be sent", async () => {
		const chat = openChat([message({ id: "old" })]);
		await chat.arrive(
			message({ id: "ours", senderId: OUR_ID, status: "pending" }),
		);

		await chat.setStatus("error");
		expect(chat.spoken()).toEqual(["Not sent"]);

		await vi.runAllTimersAsync();
		await chat.setStatus("pending");
		expect(chat.spoken()).toEqual([]);
		await chat.setStatus("error");
		expect(chat.spoken()).toEqual(["Not sent"]);
	});
});
