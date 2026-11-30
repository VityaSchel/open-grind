import { appLifecycle } from "#lib/api/app-lifecycle.svelte.ts";
import { sendMessage } from "#lib/api/messaging/messages.ts";
import type { ConversationsState } from "#lib/chat/conversations-state.svelte.ts";
import type {
	ApiResponseMessage,
	MessageDraft,
} from "#lib/model/messaging/messages.ts";
import type { OptimisticMessage } from "./merge-messages";

export type MessageDelivery = {
	tempId: string;
	draft: MessageDraft;
	replyToMessageId?: string;
};

export function pendingMessage({
	draft,
	conversationId,
	senderId,
	replyToMessage,
}: {
	draft: MessageDraft;
	conversationId: string;
	senderId: number;
	replyToMessage: ApiResponseMessage | null;
}): OptimisticMessage {
	return {
		...draft.optimistic,
		messageId: `pending-${crypto.randomUUID()}`,
		conversationId,
		senderId,
		timestamp: Date.now(),
		unsent: false,
		reactions: [],
		dynamic: false,
		replyToMessage,
		status: "pending" as const,
	};
}

export function sendBeforeSuspending(
	request: Parameters<typeof sendMessage>[0],
): ReturnType<typeof sendMessage> {
	const sending = sendMessage(request);
	appLifecycle.finishBeforeSuspending(sending);
	return sending;
}

export function inboxPreviews({
	conversations,
	message: { conversationId, timestamp },
}: {
	conversations: ConversationsState;
	message: OptimisticMessage;
}): boolean {
	return conversations.entries.some(
		({ data }) =>
			data.conversationId === conversationId &&
			data.lastActivityTimestamp === timestamp,
	);
}
