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
import type {
	MessageDraft,
	SendFailure,
} from "#lib/model/messaging/messages.ts";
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

describe("a draft that asks to hear of its failure", () => {
	async function sendFailing({
		before = () => {},
	}: { before?: (state: ConversationState) => void } = {}) {
		const send = Promise.withResolvers<unknown>();
		sendMessageMock.mockReturnValue(send.promise);
		const onFailed = vi.fn<(failure: SendFailure) => void>();
		const state = create();
		await flush();
		state.send([{ ...text("a"), onFailed }]);
		before(state);
		return { state, send, onFailed };
	}

	it("hears that it shows in the conversation", async () => {
		const { send, onFailed } = await sendFailing();

		send.reject(offline);
		await flush();

		expect(onFailed.mock.calls).toEqual([
			[{ error: offline, visible: true }],
		]);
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
		"hears that nothing shows in a conversation that %s",
		async (_what, before) => {
			const { send, onFailed } = await sendFailing({ before });

			send.reject(offline);
			await flush();

			expect(onFailed.mock.calls).toEqual([
				[{ error: offline, visible: false }],
			]);
		},
	);

	it("hears nothing when it was sent", async () => {
		const { send, onFailed } = await sendFailing();

		send.resolve(delivered("server-1", 1234));
		await flush();

		expect(onFailed).not.toHaveBeenCalled();
	});

	it("hears nothing when the server's copy arrived before the request failed", async () => {
		const { state, send, onFailed } = await sendFailing();
		Object.assign(state.messages[0]!, {
			...delivered("server-2", 1234),
			status: "sent",
		});

		send.reject(offline);
		await flush();

		expect(onFailed).not.toHaveBeenCalled();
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
