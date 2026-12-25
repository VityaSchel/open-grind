import { httpStatusOf, ProfileOutOfReachError } from "#lib/api/api-error.ts";
import { appLifecycle } from "#lib/api/app-lifecycle.svelte.ts";
import { showErrorToast } from "#lib/api/error-toast.ts";
import { errorUrn } from "#lib/api/error-urn.ts";
import { sendMessage } from "#lib/api/messaging/messages.ts";
import {
	offerEntitlementBypass,
	reportRefusedDespiteBypass,
} from "#lib/entitlements/bypass.svelte.ts";
import { reachingProfile } from "#lib/grid/profile-reach.ts";
import type { ConversationsState } from "#lib/chat/conversations-state.svelte.ts";
import type {
	ApiResponseMessage,
	MessageDraft,
} from "#lib/model/messaging/messages.ts";
import type { OptimisticMessage } from "./merge-messages";

export type MessageDelivery = {
	tempId: string;
	ref: string;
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

async function sendWithRef({
	delivery,
	...request
}: Omit<Parameters<typeof sendMessage>[0], "ref"> & {
	delivery: MessageDelivery;
}): ReturnType<typeof sendMessage> {
	try {
		return await sendMessage({ ...request, ref: delivery.ref });
	} catch (error) {
		const refused = httpStatusOf(error) !== null;
		if (refused) delivery.ref = crypto.randomUUID();
		throw error;
	}
}

export function sendBeforeSuspending({
	toUserId,
	delivery,
}: {
	toUserId: number;
	delivery: MessageDelivery;
}): ReturnType<typeof sendMessage> {
	const {
		draft: { outbound },
		replyToMessageId,
	} = delivery;
	const send = async () => {
		const message =
			typeof outbound === "function" ? await outbound() : outbound;
		return await reachingProfile({
			profileId: toUserId,
			request: () =>
				sendWithRef({ delivery, toUserId, message, replyToMessageId }),
		});
	};
	const sending = send();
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

export async function deliver({
	delivery,
	attempt,
	stillOpen,
}: {
	delivery: MessageDelivery;
	attempt: (delivery: MessageDelivery) => Promise<void>;
	stillOpen: () => boolean;
}): Promise<void> {
	try {
		await attempt(delivery);
	} catch (error) {
		const urn = errorUrn(error);
		console.error(
			`Failed to send message${urn === null ? "" : ` (${urn})`}`,
			error,
		);
		if (error instanceof ProfileOutOfReachError) {
			showErrorToast({ error, id: "chat-out-of-reach" });
			return;
		}
		if (
			stillOpen() &&
			typeof delivery.draft.outbound !== "function" &&
			delivery.draft.outbound.type === "ExpiringImage" &&
			urn === "urn:gr:err:entitlement_limit"
		) {
			const lease = await offerEntitlementBypass({
				reason: "chat.conversation.bypassReason.expiringPhotoLimit",
			});
			if (lease === null) return;
			await attempt(delivery)
				.catch(reportRefusedDespiteBypass)
				.finally(lease.release);
		}
	}
}

export class Deliveries {
	readonly #byTempId = new Map<string, MessageDelivery>();

	track(delivery: MessageDelivery): MessageDelivery {
		this.#byTempId.set(delivery.tempId, delivery);
		return delivery;
	}

	retryable(tempId: string): MessageDelivery | undefined {
		const delivery = this.#byTempId.get(tempId);
		return delivery?.draft.retryable?.() === false ? undefined : delivery;
	}

	delivered(tempId: string): void {
		this.#byTempId.delete(tempId);
	}

	discard(tempId: string): void {
		const delivery = this.#byTempId.get(tempId);
		this.#byTempId.delete(tempId);
		delivery?.draft.onDiscarded?.();
	}

	discardFailed(messages: readonly OptimisticMessage[]): void {
		for (const message of messages) {
			if (message.status === "error") this.discard(message.messageId);
		}
	}
}
