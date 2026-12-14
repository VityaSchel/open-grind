import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { getConversationMock, sendMessageMock } = vi.hoisted(() => ({
	getConversationMock: vi.fn(),
	sendMessageMock: vi.fn(),
}));

vi.mock("#lib/api/error-toast.ts", () => ({ showErrorToast: vi.fn() }));
vi.mock("#lib/entitlements/bypass.svelte.ts", () => ({
	offerEntitlementBypass: vi.fn(),
	reportRefusedDespiteBypass: vi.fn(),
}));
vi.mock("#lib/app-data/preferences.svelte.ts", () => ({
	getPreferences: () => Promise.resolve({ revealMessageRead: false }),
}));
vi.mock("#lib/api/messaging/messages.ts", async (importOriginal) => ({
	...(await importOriginal<
		typeof import("#lib/api/messaging/messages.ts")
	>()),
	sendMessage: sendMessageMock,
}));
vi.mock("#lib/util/reconcile.ts", () => ({
	reconciler: { subscribe: () => vi.fn() },
}));
vi.mock("./messages", () => ({ getConversation: getConversationMock }));
vi.mock("#lib/ws.svelte.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/ws.svelte.ts")>()),
	ws: { on: () => Promise.resolve(vi.fn()) },
}));

import { Drafts } from "#lib/chat/drafts.svelte.ts";
import { runningOn } from "#lib/test/platform.ts";
import type { MessageDraft } from "#lib/model/messaging/messages.ts";
import { ConversationState } from "./conversation-state.svelte";

const CONVERSATION_ID = "1:2";
const PEER_ID = 2;
const profile = { profileId: PEER_ID, name: "Peer" };
const offline = new Error("offline");

const flush = () => new Promise((r) => setTimeout(r, 0));
const updatePreviewMock = vi.fn();
const inboxEntries: {
	data: { conversationId: string; lastActivityTimestamp: number };
}[] = [];

const delivered = (messageId: string, timestamp: number) => ({
	messageId,
	conversationId: CONVERSATION_ID,
	senderId: PEER_ID,
	timestamp,
	type: "Text" as const,
	body: { text: messageId },
	unsent: false,
	reactions: [],
	replyToMessage: null,
});

function text(content: string): MessageDraft {
	const message = { type: "Text" as const, body: { text: content } };
	return { outbound: message, optimistic: message };
}

function create() {
	return new ConversationState({
		conversationId: CONVERSATION_ID,
		ourProfileId: 1,
		conversations: {
			setActive: () => () => {},
			getCachedConversation: () => undefined,
			setCachedConversation: () => {},
			entries: inboxEntries,
			updatePreview: updatePreviewMock,
			markRead: () => {},
			ensureLoaded: () => {},
			drafts: new Drafts(),
		} as never,
	});
}

beforeEach(() => {
	runningOn("windows");
	vi.clearAllMocks();
	sendMessageMock.mockReset();
	getConversationMock.mockResolvedValue({
		messages: [delivered("server-1", 500)],
		profile,
		pageKey: null,
		lastReadTimestamp: null,
	});
	vi.spyOn(console, "error").mockImplementation(() => {});
});

afterEach(() => {
	vi.restoreAllMocks();
});

describe("a message that could not be sent", () => {
	async function sendFailing({
		before = () => {},
		retryable,
	}: {
		before?: (state: ConversationState) => void;
		retryable?: () => boolean;
	} = {}) {
		const send = Promise.withResolvers<unknown>();
		sendMessageMock.mockReturnValueOnce(send.promise);
		const onDiscarded = vi.fn();
		const state = create();
		await flush();
		state.send([{ ...text("a"), onDiscarded, retryable }]);
		const messageId = state.messages[0]!.messageId;
		before(state);
		return { state, send, onDiscarded, messageId };
	}

	async function failed(options?: Parameters<typeof sendFailing>[0]) {
		const sending = await sendFailing(options);
		sending.send.reject(offline);
		await flush();
		return sending;
	}

	it("stays in the conversation for another try", async () => {
		const { state, onDiscarded, messageId } = await failed();

		expect(state.messages[0]).toMatchObject({ messageId, status: "error" });
		expect(state.resendable(messageId)).toBeDefined();
		expect(onDiscarded).not.toHaveBeenCalled();
	});

	it("is sent again as it was when tried again", async () => {
		const { state, messageId } = await failed();
		sendMessageMock.mockResolvedValueOnce(delivered("server-2", 1234));

		state.resendable(messageId)?.();

		expect(state.messages[0]?.status).toBe("pending");
		expect(state.resendable(messageId)).toBeUndefined();
		await flush();
		expect(sendMessageMock.mock.calls).toHaveLength(2);
		expect(sendMessageMock.mock.calls[0]?.[0]).toHaveProperty(
			"ref",
			expect.stringMatching(/^[0-9a-f-]{36}$/),
		);
		expect(sendMessageMock.mock.calls[1]).toEqual(
			sendMessageMock.mock.calls[0],
		);
		expect(state.messages[0]).toMatchObject({
			messageId: "server-2",
			status: "sent",
		});
	});

	it("is not tried again when its draft cannot be", async () => {
		const { state, messageId } = await failed({ retryable: () => false });

		state.resendable(messageId)?.();

		expect(state.resendable(messageId)).toBeUndefined();
		expect(sendMessageMock.mock.calls).toHaveLength(1);
		expect(state.messages[0]?.status).toBe("error");
	});

	it.each([
		[
			"deleted",
			(state: ConversationState, messageId: string) =>
				state.remove(messageId),
		],
		["left behind", (state: ConversationState) => state.destroy()],
	])("lets its draft go once it is %s", async (_what, drop) => {
		const { state, onDiscarded, messageId } = await failed();

		drop(state, messageId);

		expect(onDiscarded).toHaveBeenCalledOnce();
		expect(state.resendable(messageId)).toBeUndefined();
	});

	it("keeps a draft that is still being sent when the conversation is left", async () => {
		const { state, onDiscarded } = await sendFailing();

		state.destroy();

		expect(onDiscarded).not.toHaveBeenCalled();
	});

	it.each([
		[
			"was left",
			(state: ConversationState) => {
				state.destroy();
			},
		],
		[
			"became unavailable",
			(state: ConversationState) => {
				state.error = new Error("gone");
			},
		],
		[
			"was loaded anew without it",
			(state: ConversationState) => {
				state.messages = [];
			},
		],
	])(
		"lets its draft go when nothing shows it in a conversation that %s",
		async (_what, before) => {
			const { send, onDiscarded } = await sendFailing({ before });

			send.reject(offline);
			await flush();

			expect(onDiscarded).toHaveBeenCalledOnce();
		},
	);

	it("keeps nothing to try again once it was sent", async () => {
		const { state, send, onDiscarded } = await sendFailing();

		send.resolve(delivered("server-1", 1234));
		await flush();

		expect(onDiscarded).not.toHaveBeenCalled();
		expect(state.resendable("server-1")).toBeUndefined();
	});

	it("stays sent when the server's copy arrived before the request failed", async () => {
		const { state, send } = await sendFailing();
		Object.assign(state.messages[0]!, {
			...delivered("server-2", 1234),
			status: "sent",
		});

		send.reject(offline);
		await flush();

		expect(state.resendable("server-2")).toBeUndefined();
		expect(state.messages[0]?.status).toBe("sent");
	});
});

describe("the inbox preview of a chat that was left", () => {
	let activeAt = 0;

	beforeEach(() => {
		updatePreviewMock.mockImplementation(
			({ timestamp }: { timestamp: number }) => {
				activeAt = timestamp;
			},
		);
		inboxEntries.length = 0;
		inboxEntries.push({
			data: {
				conversationId: CONVERSATION_ID,
				get lastActivityTimestamp() {
					return activeAt;
				},
			},
		});
	});

	afterEach(() => {
		updatePreviewMock.mockReset();
		inboxEntries.length = 0;
	});

	async function leaveWhileSending({ sends = 1 } = {}) {
		const requests = Array.from({ length: sends }, () =>
			Promise.withResolvers<unknown>(),
		);
		for (const { promise } of requests)
			sendMessageMock.mockReturnValueOnce(promise);
		const clock = vi.spyOn(Date, "now");
		const state = create();
		await flush();
		for (const sent of requests.keys()) {
			clock.mockReturnValue(1000 + sent);
			state.send([text(`sent ${sent}`)]);
		}
		state.destroy();
		updatePreviewMock.mockClear();
		return requests;
	}

	const previews = () =>
		(
			updatePreviewMock.mock.calls as [
				{ preview: { text?: string | null } },
			][]
		).map(([{ preview }]) => preview.text);

	it("goes back to the last message that arrived when the send fails", async () => {
		const [request] = await leaveWhileSending();
		expect(activeAt).toBe(1000);

		request?.reject(offline);
		await flush();

		expect(previews()).toEqual(["server-1"]);
		expect(activeAt).toBe(500);
	});

	it("is left alone when another message replaced it", async () => {
		const [request] = await leaveWhileSending();
		activeAt = 2000;

		request?.reject(offline);
		await flush();

		expect(previews()).toEqual([]);
	});

	it("is left alone when only another chat was active at that very moment", async () => {
		const [request] = await leaveWhileSending();
		inboxEntries[0]!.data.conversationId = "1:3";

		request?.reject(offline);
		await flush();

		expect(previews()).toEqual([]);
	});

	it("is left alone when the send arrives", async () => {
		const [request] = await leaveWhileSending();

		request?.resolve(delivered("server-2", 1500));
		await flush();

		expect(previews()).toEqual([]);
	});

	it("falls back one by one when every send fails", async () => {
		const [older, newer] = await leaveWhileSending({ sends: 2 });

		newer?.reject(offline);
		await flush();
		expect(previews()).toEqual(["sent 0"]);

		older?.reject(offline);
		await flush();
		expect(previews()).toEqual(["sent 0", "server-1"]);
	});
});
