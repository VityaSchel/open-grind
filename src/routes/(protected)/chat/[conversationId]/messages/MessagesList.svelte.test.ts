// @vitest-environment jsdom

import { cleanup, render } from "@testing-library/svelte";
import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const {
	messagePropsSeen,
	rowRenders,
	deleteMessageForMeMock,
	unsendMessageMock,
	offerBypassMock,
	reportRefusedMock,
	showErrorToastMock,
	setMediaRenewalMock,
} = vi.hoisted(() => ({
	messagePropsSeen: [] as Record<string, unknown>[],
	rowRenders: [] as Record<string, unknown>[],
	deleteMessageForMeMock: vi.fn(),
	unsendMessageMock: vi.fn(),
	offerBypassMock: vi.fn(),
	reportRefusedMock: vi.fn(),
	showErrorToastMock: vi.fn(),
	setMediaRenewalMock: vi.fn(),
}));

vi.mock("./message/Message.svelte", () => ({
	default: (_anchor: unknown, props: Record<string, unknown>) => {
		messagePropsSeen.push(props);
		$effect(() => {
			const { message, indexInStack, stackLength, dayStart, isRead } =
				props;
			rowRenders.push({
				messageId: (message as OptimisticMessage).messageId,
				indexInStack,
				stackLength,
				dayStart,
				isRead,
			});
		});
	},
}));
vi.mock("./message/media-renewal", () => ({
	setMediaRenewal: setMediaRenewalMock,
}));
vi.mock("#lib/api/messaging/messages.ts", () => ({
	deleteMessageForMe: deleteMessageForMeMock,
	unsendMessage: unsendMessageMock,
}));
vi.mock("#lib/api/error-toast.ts", () => ({
	showErrorToast: showErrorToastMock,
}));
vi.mock("#lib/api/error-copy.ts", () => ({ promptCopyError: vi.fn() }));
vi.mock("#lib/entitlements/bypass.svelte.ts", () => ({
	offerEntitlementBypass: offerBypassMock,
	reportRefusedDespiteBypass: reportRefusedMock,
}));

const conversationState = vi.hoisted<{ current: unknown }>(() => ({
	current: null,
}));
vi.mock("../conversation-state.svelte", () => ({
	getConversationState: () => () => conversationState.current,
}));

import { ApiError } from "#lib/api/api-error.ts";
import {
	mergeServerMessages,
	type OptimisticMessage,
	sentMessages,
} from "../merge-messages";
import MessagesList from "./MessagesList.svelte";

const CONVERSATION_ID = "1:2";
const MESSAGE_ID = "m1";
const OUR_ID = 1;
const THEIR_ID = 2;
const OLDEST_TIMESTAMP = Date.UTC(2026, 5, 5, 12, 1, 5);
const OLDEST_DAY_START = new Date(OLDEST_TIMESTAMP).setHours(0, 0, 0, 0);

const revert = vi.fn();
const renewMediaMock = vi.fn(() => Promise.resolve());
const remove = vi.fn(() => ({ revert: vi.fn() }));
const resendable = vi.fn<(messageId: string) => (() => void) | undefined>();

const paywall = () =>
	new ApiError({
		message: "API request failed with status 402",
		request: { method: "POST", path: "/v4/chat/message/unsend" },
		response: {
			status: 402,
			body: JSON.stringify({
				type: "urn:gr:err:tiered_feature",
				featureValue: "UnsentMessage",
			}),
		},
	});

function textMessage({
	messageId,
	senderId,
	timestamp,
	status = "sent",
}: Pick<OptimisticMessage, "messageId" | "senderId" | "timestamp"> & {
	status?: OptimisticMessage["status"];
}): OptimisticMessage {
	return {
		messageId,
		conversationId: CONVERSATION_ID,
		senderId,
		timestamp,
		type: "Text",
		body: { text: "hi" },
		reactions: [],
		unsent: false,
		dynamic: false,
		status,
	};
}

function conversationWith(messages: OptimisticMessage[]) {
	return {
		conversationId: CONVERSATION_ID,
		ourProfileId: OUR_ID,
		lastReadTimestamp: null,
		messages,
		markMessageAsUnsent: vi.fn(() => ({ revert })),
		remove,
		resendable,
		reactTo: vi.fn(),
		reportRead: vi.fn(),
		setReplyTo: vi.fn(),
		dynamicRefresh: { renewMedia: renewMediaMock },
	};
}

function renderOwnMessage({
	status = "sent",
}: { status?: OptimisticMessage["status"] } = {}) {
	conversationState.current = conversationWith([
		textMessage({
			messageId: MESSAGE_ID,
			senderId: OUR_ID,
			timestamp: 1000,
			status,
		}),
	]);
	render(MessagesList, { seenMessageIds: new Set<string>() });
	expect(messagePropsSeen).toHaveLength(1);
	return messagePropsSeen[0]!;
}

function renderLiveConversation() {
	const live = $state(
		conversationWith([
			textMessage({
				messageId: "c",
				senderId: THEIR_ID,
				timestamp: Date.UTC(2026, 5, 5, 12, 2, 10),
			}),
			textMessage({
				messageId: "b",
				senderId: OUR_ID,
				timestamp: Date.UTC(2026, 5, 5, 12, 1, 30),
			}),
			textMessage({
				messageId: "a",
				senderId: OUR_ID,
				timestamp: OLDEST_TIMESTAMP,
			}),
		]),
	);
	conversationState.current = live;
	render(MessagesList, { seenMessageIds: new Set<string>() });
	flushSync();
	expect(rowRenders).toEqual([
		{
			messageId: "a",
			indexInStack: 0,
			stackLength: 2,
			dayStart: OLDEST_DAY_START,
			isRead: null,
		},
		{
			messageId: "b",
			indexInStack: 1,
			stackLength: 2,
			dayStart: undefined,
			isRead: null,
		},
		{
			messageId: "c",
			indexInStack: 0,
			stackLength: 1,
			dayStart: undefined,
			isRead: null,
		},
	]);
	rowRenders.length = 0;
	return live;
}

beforeEach(() => {
	vi.clearAllMocks();
	messagePropsSeen.length = 0;
	rowRenders.length = 0;
	vi.spyOn(console, "error").mockImplementation(() => {});
});

afterEach(() => {
	cleanup();
	vi.restoreAllMocks();
});

describe("MessagesList rows", () => {
	it("leaves every mounted row alone when a message arrives in a stack of its own", () => {
		const live = renderLiveConversation();

		live.messages = [
			textMessage({
				messageId: "d",
				senderId: THEIR_ID,
				timestamp: Date.UTC(2026, 5, 5, 12, 3, 0),
			}),
			...live.messages,
		];
		flushSync();

		expect(rowRenders).toEqual([
			{
				messageId: "d",
				indexInStack: 0,
				stackLength: 1,
				dayStart: undefined,
				isRead: null,
			},
		]);
	});

	it("leaves every mounted row alone when a refresh finds one new message", () => {
		const live = renderLiveConversation();

		live.messages = mergeServerMessages({
			local: live.messages,
			localIdsAtFetchStart: live.messages.map((m) => m.messageId),
			server: [
				textMessage({
					messageId: "d",
					senderId: THEIR_ID,
					timestamp: Date.UTC(2026, 5, 5, 12, 3, 0),
				}),
				...sentMessages($state.snapshot(live.messages)),
			],
		}).messages;
		flushSync();

		expect(rowRenders).toEqual([
			{
				messageId: "d",
				indexInStack: 0,
				stackLength: 1,
				dayStart: undefined,
				isRead: null,
			},
		]);
	});

	it("re-renders only the stack a new message joins", () => {
		const live = renderLiveConversation();

		live.messages = [
			textMessage({
				messageId: "d",
				senderId: THEIR_ID,
				timestamp: Date.UTC(2026, 5, 5, 12, 2, 40),
			}),
			...live.messages,
		];
		flushSync();

		expect(rowRenders).toHaveLength(2);
		expect(rowRenders).toEqual(
			expect.arrayContaining([
				{
					messageId: "c",
					indexInStack: 0,
					stackLength: 2,
					dayStart: undefined,
					isRead: null,
				},
				{
					messageId: "d",
					indexInStack: 1,
					stackLength: 2,
					dayStart: undefined,
					isRead: null,
				},
			]),
		);
	});

	it("moves the read receipt to a newer message of ours and touches no other row", () => {
		const live = renderLiveConversation();
		live.messages = [
			textMessage({
				messageId: "d",
				senderId: OUR_ID,
				timestamp: Date.UTC(2026, 5, 5, 12, 3, 0),
			}),
			...live.messages,
		];
		flushSync();
		expect(rowRenders).toEqual([
			{
				messageId: "d",
				indexInStack: 0,
				stackLength: 1,
				dayStart: undefined,
				isRead: false,
			},
		]);
		rowRenders.length = 0;

		live.messages = [
			textMessage({
				messageId: "e",
				senderId: OUR_ID,
				timestamp: Date.UTC(2026, 5, 5, 12, 4, 0),
			}),
			...live.messages,
		];
		flushSync();

		expect(rowRenders).toHaveLength(2);
		expect(rowRenders).toEqual(
			expect.arrayContaining([
				{
					messageId: "d",
					indexInStack: 0,
					stackLength: 1,
					dayStart: undefined,
					isRead: null,
				},
				{
					messageId: "e",
					indexInStack: 0,
					stackLength: 1,
					dayStart: undefined,
					isRead: false,
				},
			]),
		);
	});

	it("re-renders only the stack a removed message leaves behind", () => {
		const live = renderLiveConversation();

		live.messages.splice(1, 1);
		flushSync();

		expect(rowRenders).toEqual([
			{
				messageId: "a",
				indexInStack: 0,
				stackLength: 1,
				dayStart: OLDEST_DAY_START,
				isRead: null,
			},
		]);
	});

	it("leaves every row's layout alone when a send status changes", () => {
		const live = renderLiveConversation();

		live.messages[1]!.status = "error";
		flushSync();

		expect(rowRenders).toEqual([]);
		expect(messagePropsSeen[1]!.status).toBe("error");
	});
});

describe("MessagesList media renewal", () => {
	it("lets its messages renew the chat's signed media", async () => {
		renderOwnMessage();
		const renew = setMediaRenewalMock.mock.lastCall?.[0] as () => unknown;

		await renew();

		expect(renewMediaMock).toHaveBeenCalledOnce();
	});
});

describe("MessagesList actions", () => {
	it("deletes a sent message on the server", async () => {
		const { onDelete } = renderOwnMessage();
		await (
			onDelete as (handoff: { fromKeyboard: boolean }) => Promise<void>
		)({ fromKeyboard: false });

		expect(remove).toHaveBeenCalledWith(MESSAGE_ID);
		expect(deleteMessageForMeMock).toHaveBeenCalledWith({
			conversationId: CONVERSATION_ID,
			messageId: MESSAGE_ID,
		});
	});

	it("deletes a message that failed to send without asking the server", async () => {
		const { onDelete } = renderOwnMessage({ status: "error" });
		await (
			onDelete as (handoff: { fromKeyboard: boolean }) => Promise<void>
		)({ fromKeyboard: false });

		expect(remove).toHaveBeenCalledWith(MESSAGE_ID);
		expect(deleteMessageForMeMock).not.toHaveBeenCalled();
		expect(showErrorToastMock).not.toHaveBeenCalled();
	});

	it("puts a sent message back when deleting it fails", async () => {
		deleteMessageForMeMock.mockRejectedValueOnce(new Error("offline"));

		const { onDelete } = renderOwnMessage();
		await (
			onDelete as (handoff: { fromKeyboard: boolean }) => Promise<void>
		)({ fromKeyboard: false });

		expect(showErrorToastMock).toHaveBeenCalledWith(
			expect.objectContaining({ label: "Couldn’t delete message" }),
		);
		expect(remove.mock.results[0]!.value.revert).toHaveBeenCalledOnce();
	});

	it("offers neither delete nor unsend while a message is still sending", () => {
		const { onDelete, onUnsend } = renderOwnMessage({ status: "pending" });

		expect(onDelete).toBeUndefined();
		expect(onUnsend).toBeUndefined();
	});

	it("offers no unsend for a message that failed to send", () => {
		expect(renderOwnMessage({ status: "error" }).onUnsend).toBeUndefined();
	});

	it("hands a message the conversation's way to send it again", () => {
		const retry = vi.fn();
		resendable.mockReturnValueOnce(retry);

		const { onRetry } = renderOwnMessage({ status: "error" });

		expect(resendable).toHaveBeenCalledWith(MESSAGE_ID);
		expect(onRetry).toBe(retry);
	});
});

describe("MessagesList unsend", () => {
	const UNSEND_REASON = "chat.conversation.bypassReason.unsend";

	const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

	function grantLease() {
		const release = vi.fn(() => Promise.resolve());
		offerBypassMock.mockResolvedValue({ release });
		return release;
	}

	it("offers the bypass and puts the message back when unsend is paywalled", async () => {
		unsendMessageMock.mockRejectedValue(paywall());
		offerBypassMock.mockResolvedValue(null);

		const unsend = renderOwnMessage().onUnsend as () => void;
		unsend();
		await vi.waitFor(() => expect(offerBypassMock).toHaveBeenCalled());

		expect(offerBypassMock).toHaveBeenCalledExactlyOnceWith({
			reason: UNSEND_REASON,
		});
		expect(revert).toHaveBeenCalledOnce();
		expect(showErrorToastMock).not.toHaveBeenCalled();
	});

	it("leaves the message in place without a toast when the bypass is declined", async () => {
		unsendMessageMock.mockRejectedValue(paywall());
		offerBypassMock.mockResolvedValue(null);

		const unsend = renderOwnMessage().onUnsend as () => void;
		unsend();
		await vi.waitFor(() => expect(offerBypassMock).toHaveBeenCalled());
		await settle();

		expect(unsendMessageMock).toHaveBeenCalledOnce();
		expect(revert).toHaveBeenCalledOnce();
		expect(reportRefusedMock).not.toHaveBeenCalled();
		expect(showErrorToastMock).not.toHaveBeenCalled();
	});

	it("unsends again under the granted lease and releases it after the retry settles", async () => {
		const retry = Promise.withResolvers<undefined>();
		unsendMessageMock
			.mockRejectedValueOnce(paywall())
			.mockReturnValueOnce(retry.promise);
		const release = grantLease();

		const unsend = renderOwnMessage().onUnsend as () => void;
		unsend();
		await vi.waitFor(() =>
			expect(unsendMessageMock).toHaveBeenCalledTimes(2),
		);
		await settle();

		expect(unsendMessageMock).toHaveBeenNthCalledWith(2, {
			conversationId: CONVERSATION_ID,
			messageId: MESSAGE_ID,
		});
		expect(release).not.toHaveBeenCalled();

		retry.resolve(undefined);
		await vi.waitFor(() => expect(release).toHaveBeenCalledOnce());

		expect(revert).toHaveBeenCalledOnce();
		expect(reportRefusedMock).not.toHaveBeenCalled();
		expect(showErrorToastMock).not.toHaveBeenCalled();
	});

	it("reports a retry refused despite the bypass, puts the message back and still releases the lease", async () => {
		const refusal = paywall();
		unsendMessageMock
			.mockRejectedValueOnce(paywall())
			.mockRejectedValueOnce(refusal);
		const release = grantLease();

		const unsend = renderOwnMessage().onUnsend as () => void;
		unsend();
		await vi.waitFor(() => expect(release).toHaveBeenCalledOnce());

		expect(reportRefusedMock).toHaveBeenCalledOnce();
		expect(reportRefusedMock.mock.calls[0]?.[0]).toBe(refusal);
		expect(revert).toHaveBeenCalledTimes(2);
		expect(revert.mock.invocationCallOrder[1]).toBeLessThan(
			release.mock.invocationCallOrder[0]!,
		);
		expect(reportRefusedMock.mock.invocationCallOrder[0]).toBeLessThan(
			release.mock.invocationCallOrder[0]!,
		);
		expect(offerBypassMock).toHaveBeenCalledOnce();
		expect(showErrorToastMock).not.toHaveBeenCalled();
	});

	it("falls back to a toast for a plain unsend failure", async () => {
		const failure = new Error("offline");
		unsendMessageMock.mockRejectedValue(failure);

		const unsend = renderOwnMessage().onUnsend as () => void;
		unsend();
		await vi.waitFor(() => expect(showErrorToastMock).toHaveBeenCalled());

		expect(showErrorToastMock).toHaveBeenCalledExactlyOnceWith({
			label: "Couldn’t unsend message",
			error: failure,
		});
		expect(offerBypassMock).not.toHaveBeenCalled();
		expect(revert).toHaveBeenCalledOnce();
	});
});
