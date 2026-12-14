import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { getConversation, fetchRest, updatePreview, callMethod, sendCommand } =
	vi.hoisted(() => ({
		getConversation: vi.fn<() => Promise<unknown>>(),
		fetchRest:
			vi.fn<(path: string, options: unknown) => Promise<unknown>>(),
		updatePreview: vi.fn(),
		callMethod:
			vi.fn<(method: string, args?: unknown) => Promise<unknown>>(),
		sendCommand: vi.fn<(command: unknown) => Promise<unknown>>(),
	}));

vi.mock("#lib/api/sign-out.ts", () => ({ onSignOut: () => {} }));
vi.mock("#lib/api/methods.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/methods.ts")>()),
	callMethod,
}));
vi.mock("#lib/haptics.ts", () => ({ playHaptic: vi.fn() }));
vi.mock("#lib/platform/voice-recorder.ts", () => ({
	startVoice: vi.fn(),
	beginVoice: vi.fn(),
	finishVoice: vi.fn(),
	uploadVoice: vi.fn(),
	cancelVoice: vi.fn(),
	answerVoicePing: vi.fn(),
}));
vi.mock("./voice-message-toasts", () => ({ voiceMessageToasts: {} }));
vi.mock("#lib/api/error-toast.ts", () => ({ showErrorToast: vi.fn() }));
vi.mock("#lib/api/transport.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/api/transport.ts")>()),
	fetchRest,
}));
vi.mock("#lib/app-data/preferences.svelte.ts", () => ({
	getPreferences: () => Promise.resolve({ revealMessageRead: false }),
}));
vi.mock("#lib/entitlements/bypass.svelte.ts", () => ({
	offerEntitlementBypass: vi.fn(),
	reportRefusedDespiteBypass: vi.fn(),
}));
vi.mock("#lib/util/reconcile.ts", () => ({
	reconciler: { subscribe: () => () => {} },
}));
vi.mock("#lib/ws.svelte.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/ws.svelte.ts")>()),
	ws: { on: () => Promise.resolve(() => {}), sendCommand },
}));
vi.mock("@tauri-apps/api/event", async (importOriginal) => ({
	...(await importOriginal<typeof import("@tauri-apps/api/event")>()),
	listen: () => Promise.resolve(() => {}),
}));
vi.mock("../../messages", () => ({ getConversation }));

import { UNFINISHED_PATIENCE_MS } from "#lib/api/app-lifecycle.svelte.ts";
import { Drafts } from "#lib/chat/drafts.svelte.ts";
import { runningOn } from "#lib/test/platform.ts";
import { setVisibility } from "#lib/test/visibility.ts";
import { ConversationState } from "../../conversation-state.svelte";
import { HANDOVER_PATIENCE_MS } from "./voice-recording-delivery";
import {
	answerFinish,
	attemptOf,
	last,
	LONG_ENOUGH,
	openRecorder,
	type Recorder,
	recordLongEnough,
	settle,
	UPLOADED,
	useRecorderClock,
	waitForTheReason,
} from "./voice-recording-test-helpers";

let request = Promise.withResolvers<unknown>();
const opened: Recorder[] = [];

useRecorderClock();

beforeEach(() => {
	request = Promise.withResolvers();
	runningOn("windows");
	getConversation.mockReset();
	getConversation.mockResolvedValue({
		messages: [],
		profile: { profileId: 2 },
		pageKey: null,
		lastReadTimestamp: null,
	});
	fetchRest.mockReset();
	fetchRest.mockReturnValue(request.promise);
	updatePreview.mockReset();
	callMethod.mockReset();
	callMethod.mockResolvedValue(null);
	sendCommand.mockReset();
	sendCommand.mockReturnValue(request.promise);
});

afterEach(async () => {
	const over = new Error("the test is over");
	for (const { calls } of opened.splice(0)) {
		for (const { answer } of calls.finish) answer.resolve(null);
		for (const { answer } of calls.upload) answer.reject(over);
	}
	request.promise.catch(() => {});
	request.reject(over);
	await waitForTheReason();
});

async function openConversation() {
	const conversation = new ConversationState({
		conversationId: "1:2",
		ourProfileId: 1,
		conversations: {
			setActive: () => () => {},
			getCachedConversation: () => undefined,
			setCachedConversation: () => {},
			entries: [],
			updatePreview,
			markRead: () => {},
			ensureLoaded: () => {},
			remove: () => ({ revert: () => {} }),
			drafts: new Drafts(),
		} as never,
	});
	await settle();
	const recorder = openRecorder({
		sendMessages: (drafts) => conversation.send(drafts),
	});
	opened.push(recorder);
	return { conversation, recorder };
}

const sentMessages = () => fetchRest.mock.calls;

const voiceMessage = {
	type: "Audio",
	target: { type: "Direct", targetId: 2 },
	body: { mediaId: UPLOADED.mediaId },
	ref: expect.any(String),
};

describe("a voice message", () => {
	it.each([
		["stays open", () => {}],
		[
			"is left right after",
			(conversation: ConversationState) => conversation.destroy(),
		],
	])(
		"reaches its conversation when the screen %s",
		async (_what, happen: (conversation: ConversationState) => void) => {
			const { conversation, recorder } = await openConversation();
			await recordLongEnough({ recorder, mode: "hold" });
			recorder.recording.release();
			happen(conversation);
			recorder.recording.destroy();
			await vi.advanceTimersByTimeAsync(2 * HANDOVER_PATIENCE_MS);
			await answerFinish({ recorder, finished: LONG_ENOUGH });
			last(recorder.calls.upload).answer.resolve(UPLOADED);
			await settle();
			expect(sentMessages()).toEqual([
				[
					"/v4/chat/message/send",
					{ method: "POST", body: voiceMessage },
				],
			]);
			expect(recorder.toasts.showSendFailure).not.toHaveBeenCalled();
		},
	);

	it("is in the conversation the moment the finger lifts", async () => {
		const { conversation, recorder } = await openConversation();
		await recordLongEnough({ recorder, mode: "hold" });
		recorder.recording.release();
		expect(conversation.messages).toMatchObject([
			{
				type: "Audio",
				status: "pending",
				body: { length: LONG_ENOUGH.durationMs },
			},
		]);
	});

	it("of a recorder that kept nothing fails where it was sent", async () => {
		const { conversation, recorder } = await openConversation();
		await recordLongEnough({ recorder, mode: "hold" });
		recorder.recording.release();
		await answerFinish({ recorder, finished: null });
		await waitForTheReason();
		expect(conversation.messages).toMatchObject([{ status: "error" }]);
		expect(sentMessages()).toEqual([]);
		expect(recorder.toasts.showProblem.mock.calls).toEqual([["failed"]]);
	});

	it("is discarded by a conversation that is already gone", async () => {
		const { conversation, recorder } = await openConversation();
		await recordLongEnough({ recorder, mode: "hold" });
		conversation.destroy();
		recorder.recording.release();
		await answerFinish({ recorder, finished: LONG_ENOUGH });
		await vi.advanceTimersByTimeAsync(HANDOVER_PATIENCE_MS);
		expect(recorder.calls.upload).toEqual([]);
		expect(recorder.bridge.cancelVoice).toHaveBeenCalledOnce();
		expect(recorder.toasts.showSendFailure).toHaveBeenCalledOnce();
	});
});

const offline = new Error("offline");

async function releaseInto(recorder: Recorder) {
	await recordLongEnough({ recorder, mode: "hold" });
	recorder.recording.release();
}

async function uploadFrom(recorder: Recorder) {
	await answerFinish({ recorder, finished: LONG_ENOUGH });
	last(recorder.calls.upload).answer.resolve(UPLOADED);
	await settle();
}

describe("a voice message that fails after its upload", () => {
	beforeEach(() => {
		fetchRest.mockRejectedValue(offline);
	});

	it("is marked in the open conversation, without a toast", async () => {
		const { conversation, recorder } = await openConversation();
		await releaseInto(recorder);

		await uploadFrom(recorder);

		expect(conversation.messages).toMatchObject([{ status: "error" }]);
		expect(recorder.toasts.showSendFailure).not.toHaveBeenCalled();
	});

	it("is let go quietly once its conversation was left", async () => {
		const { conversation, recorder } = await openConversation();
		await releaseInto(recorder);
		recorder.recording.destroy();
		conversation.destroy();

		await uploadFrom(recorder);

		expect(recorder.toasts.showSendFailure).not.toHaveBeenCalled();
		expect(recorder.bridge.cancelVoice.mock.calls).toEqual([
			[attemptOf(recorder)],
		]);
	});

	it("is sent again without another upload when tried again", async () => {
		const { conversation, recorder } = await openConversation();
		await releaseInto(recorder);
		await uploadFrom(recorder);
		const messageId = conversation.messages[0]!.messageId;

		conversation.resendable(messageId)?.();
		await settle();

		const send = [
			"/v4/chat/message/send",
			{ method: "POST", body: voiceMessage },
		];
		expect(recorder.calls.upload).toHaveLength(1);
		expect(sentMessages()).toEqual([send, send]);
	});
});

describe("a voice message that cannot be uploaded", () => {
	async function failToUpload() {
		const { conversation, recorder } = await openConversation();
		await releaseInto(recorder);
		await answerFinish({ recorder, finished: LONG_ENOUGH });
		last(recorder.calls.upload).answer.reject(offline);
		await settle();
		const messageId = conversation.messages[0]!.messageId;
		return { conversation, recorder, messageId };
	}

	it("keeps its recording for another try while it shows", async () => {
		const { conversation, recorder, messageId } = await failToUpload();

		expect(conversation.messages).toMatchObject([{ status: "error" }]);
		expect(conversation.resendable(messageId)).toBeDefined();
		expect(recorder.bridge.cancelVoice).not.toHaveBeenCalled();
		expect(recorder.toasts.showSendFailure).not.toHaveBeenCalled();
	});

	it("is uploaded and sent when tried again", async () => {
		const { conversation, recorder, messageId } = await failToUpload();

		conversation.resendable(messageId)?.();
		await settle();
		last(recorder.calls.upload).answer.resolve(UPLOADED);
		await settle();

		expect(recorder.calls.upload).toHaveLength(2);
		expect(sentMessages()).toEqual([
			["/v4/chat/message/send", { method: "POST", body: voiceMessage }],
		]);
		expect(conversation.messages).toMatchObject([{ status: "pending" }]);
	});

	it.each([
		[
			"deleted",
			(conversation: ConversationState, messageId: string) =>
				conversation.remove(messageId),
		],
		[
			"left behind",
			(conversation: ConversationState) => conversation.destroy(),
		],
	])("wipes its recording once it is %s", async (_what, drop) => {
		const { conversation, recorder, messageId } = await failToUpload();

		drop(conversation, messageId);

		expect(recorder.bridge.cancelVoice.mock.calls).toEqual([
			[attemptOf(recorder)],
		]);
	});
});

describe.each([
	["is still open", () => {}],
	["was left", (conversation: ConversationState) => conversation.destroy()],
])(
	"a voice message whose conversation %s",
	(_what, happen: (conversation: ConversationState) => void) => {
		it("fails quietly when it cannot be uploaded", async () => {
			const { conversation, recorder } = await openConversation();
			await releaseInto(recorder);
			happen(conversation);
			await answerFinish({ recorder, finished: LONG_ENOUGH });

			last(recorder.calls.upload).answer.reject(offline);
			await settle();

			expect(recorder.toasts.showSendFailure).not.toHaveBeenCalled();
			expect(recorder.toasts.showProblem).not.toHaveBeenCalled();
		});

		it("is explained once when nothing was kept of it", async () => {
			const { conversation, recorder } = await openConversation();
			await releaseInto(recorder);
			happen(conversation);

			await answerFinish({ recorder, finished: null });
			await waitForTheReason();

			expect(recorder.toasts.showProblem.mock.calls).toEqual([
				["failed"],
			]);
			expect(recorder.toasts.showSendFailure).not.toHaveBeenCalled();
		});
	},
);

describe.each(["android", "ios"] as const)(
	"leaving the app on %s right after a release",
	(os) => {
		const REPLIED_TO = {
			messageId: "quoted",
			conversationId: "1:2",
			senderId: 2,
			timestamp: 5,
			unsent: false,
			reactions: [],
			dynamic: false,
			type: "Text",
			body: { text: "hi" },
		};
		const toldNative = () => callMethod.mock.calls;
		const DEACTIVATED = ["set_app_active", { active: false }];

		beforeEach(() => {
			runningOn(os);
			getConversation.mockResolvedValue({
				messages: [REPLIED_TO],
				profile: { profileId: 2 },
				pageKey: null,
				lastReadTimestamp: null,
			});
		});

		afterEach(async () => {
			setVisibility("visible");
			await vi.advanceTimersByTimeAsync(UNFINISHED_PATIENCE_MS);
		});

		it("keeps the app active until the request of a message is answered", async () => {
			const { recorder } = await openConversation();
			await releaseInto(recorder);

			setVisibility("hidden");
			await uploadFrom(recorder);
			expect(sentMessages()).toHaveLength(1);
			expect(toldNative()).toEqual([]);

			request.reject(offline);
			await settle();
			expect(toldNative()).toEqual([DEACTIVATED]);
		});

		it("keeps the socket up that a reply is sent over", async () => {
			const { conversation, recorder } = await openConversation();
			conversation.setReplyTo(conversation.messages[0]!);
			await releaseInto(recorder);

			setVisibility("hidden");
			await uploadFrom(recorder);
			expect(sendCommand).toHaveBeenCalledWith(
				expect.objectContaining({
					payload: expect.objectContaining({
						replyToMessageId: "quoted",
					}),
				}),
			);
			expect(toldNative()).toEqual([]);

			request.resolve({ ...REPLIED_TO, messageId: "sent" });
			await settle();
			expect(toldNative()).toEqual([DEACTIVATED]);
		});

		it("protects every other message just the same", async () => {
			const { conversation } = await openConversation();
			const text = { type: "Text" as const, body: { text: "hi" } };
			conversation.send([{ outbound: text, optimistic: text }]);

			setVisibility("hidden");
			await settle();

			expect(toldNative()).toEqual([]);
		});
	},
);
