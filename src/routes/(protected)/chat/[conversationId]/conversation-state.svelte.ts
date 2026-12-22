/* eslint max-lines: ["error", { "max": 606, "skipBlankLines": true, "skipComments": true }] -- Keep the fetch snapshot beside its reconciliation. */

import { createContext } from "svelte";
import { SvelteSet } from "svelte/reactivity";

import { showErrorToast } from "#lib/api/error-toast.ts";
import { markConversationAsRead } from "#lib/api/messaging/conversations.ts";
import {
	ConversationUnavailableError,
	reactToMessage,
} from "#lib/api/messaging/messages.ts";
import { getPreferences } from "#lib/app-data/preferences.svelte.ts";
import { t } from "#lib/i18n/index.ts";
import { previewFromMessage } from "#lib/model/messaging/message-preview.ts";
import { reconciler } from "#lib/util/reconcile.ts";
import {
	chatV1ConversationDeleteEventSchema,
	chatV1ConversationReadEventSchema,
	chatV1MessageSentEventSchema,
	stopListening,
	ws,
} from "#lib/ws.svelte.ts";
import type { ConversationsState } from "#lib/chat/conversations-state.svelte.ts";
import type {
	ApiResponseMessage,
	MessageDraft,
} from "#lib/model/messaging/messages.ts";
import { DynamicMessagesRefresh } from "./dynamic-refresh";
import {
	matchPendingEcho,
	mergeServerMessages,
	type OptimisticMessage,
	previewedMessage,
	removeDuplicateMessages,
	sentMessages,
} from "./merge-messages";
import { getConversation } from "./messages";
import {
	deliver,
	Deliveries,
	inboxPreviews,
	type MessageDelivery,
	pendingMessage,
	sendBeforeSuspending,
} from "./outgoing-messages";
import { ReadReceiptQueue } from "./read-receipts";

export type { OptimisticMessage };

export type ConversationProfile = Awaited<
	ReturnType<typeof getConversation>
>["profile"];

function asSent(message: ApiResponseMessage): OptimisticMessage {
	return { ...message, status: "sent" };
}

export class ConversationState {
	messages: OptimisticMessage[] = $state([]);
	profile: ConversationProfile | null = $state(null);
	pageKey: string | null = $state(null);
	loading = $state(true);
	loadingMore = $state(false);
	refreshing = $state(false);
	refreshFailed = $state(false);
	error: Error | null = $state(null);
	lastReadTimestamp: number | null = $state(null);
	// Resolved from the stored id on every read, so unsending, deleting or
	// failing to load the target drops the quote with no clearing code.
	readonly replyTo: ApiResponseMessage | null = $derived.by(() => {
		const messageId = this.#conversations.drafts.replyTo(
			this.conversationId,
		);
		if (messageId === null) return null;
		const target = this.messages.find(
			(message) => message.messageId === messageId,
		);
		return target && !target.unsent ? target : null;
	});

	readonly conversationId: string;
	readonly ourProfileId: number;

	#conversations: ConversationsState;
	#releaseActive: () => void;
	#readReceipts = new ReadReceiptQueue({
		markRead: (messageId) => this.#markRead(messageId),
	});
	#unsubscribeReconcile: () => void;
	readonly dynamicRefresh: DynamicMessagesRefresh;

	constructor({
		conversationId,
		ourProfileId,
		conversations,
	}: {
		conversationId: string;
		ourProfileId: number;
		conversations: ConversationsState;
	}) {
		this.conversationId = conversationId;
		this.ourProfileId = ourProfileId;
		this.#conversations = conversations;
		this.#releaseActive = conversations.setActive(conversationId);
		void this.#initialLoad();

		this.#unsubscribeReconcile = reconciler.subscribe(() => this.refresh());

		this.#wsPromises.push(
			ws.on(
				"chat.v1.message_sent",
				chatV1MessageSentEventSchema,
				(event) => {
					if (this.#destroyed) return;
					const incoming = event.payload;
					if (incoming.conversationId !== this.conversationId) return;

					const existing = this.messages.find(
						(m) => m.messageId === incoming.messageId,
					);
					if (existing) {
						const moved = existing.timestamp !== incoming.timestamp;
						Object.assign(existing, incoming, {
							status: "sent" as const,
						});
						if (moved) this.#resortNewestFirst();
						this.#syncCache();
						return;
					}

					if (incoming.senderId === this.ourProfileId) {
						const pending = matchPendingEcho({
							messages: this.messages,
							incoming,
						});
						if (pending) {
							this.#adoptServerVersion({
								message: pending,
								server: incoming,
							});
							return;
						}
					}

					const newestTimestamp = this.messages.reduce(
						(max, m) => Math.max(max, m.timestamp),
						Number.NEGATIVE_INFINITY,
					);
					if (incoming.timestamp < newestTimestamp) return;

					const msg = asSent(incoming);
					this.messages = [msg, ...this.messages];
					this.#syncCache();
					if (msg.senderId !== this.ourProfileId) {
						void this.reportRead({
							messageId: msg.messageId,
							timestamp: msg.timestamp,
						});
					}
				},
			),
			ws.on(
				"chat.v1.conversation_read",
				chatV1ConversationReadEventSchema,
				(event) => {
					if (this.#destroyed) return;
					if (event.payload.conversationId !== this.conversationId)
						return;
					if (event.payload.profileId === this.ourProfileId) return;
					if (this.#advanceLastRead(event.payload.timestamp))
						this.#syncCache();
				},
			),
			ws.on(
				"chat.v1.conversation.delete",
				chatV1ConversationDeleteEventSchema,
				(event) => {
					if (this.#destroyed) return;
					if (
						!event.payload.conversationIds.includes(
							this.conversationId,
						)
					)
						return;
					void this.refresh();
				},
			),
		);
		this.dynamicRefresh = new DynamicMessagesRefresh({
			conversationId,
			messages: () => this.messages,
			commit: (messages) => this.#commitMessages(messages),
			reconcile: () => this.refresh(),
			paused: () => this.error !== null,
		});
	}

	#wsPromises: Promise<() => void>[] = [];
	#deliveries = new Deliveries();
	#removedIds = new SvelteSet<string>();

	#destroyed = false;
	#refreshRequestedSinceFetchStart = false;
	get destroyed(): boolean {
		return this.#destroyed;
	}
	destroy(): void {
		if (this.#destroyed) return;
		this.#destroyed = true;
		this.#releaseActive();
		stopListening(this.#wsPromises);
		this.#wsPromises = [];
		this.#unsubscribeReconcile();
		this.#readReceipts.destroy();
		this.dynamicRefresh.destroy();
		this.#deliveries.discardFailed(this.messages);
	}

	async refresh(): Promise<void> {
		if (this.#destroyed) return;
		if (this.loading || this.refreshing) {
			this.#refreshRequestedSinceFetchStart = true;
			return;
		}
		this.refreshing = true;
		this.refreshFailed = false;
		this.#refreshRequestedSinceFetchStart = false;
		const localIdsAtFetchStart = this.messages.map((m) => m.messageId);
		try {
			const result = await getConversation({
				conversationId: this.conversationId,
			});
			if (this.#destroyed) return;

			this.profile = result.profile;
			this.error = null;

			const { messages, fresh, changed, restartsPaging } =
				mergeServerMessages({
					local: this.messages,
					server: result.messages.filter(
						(m) => !this.#removedIds.has(m.messageId),
					),
					localIdsAtFetchStart,
				});

			this.#advanceLastRead(result.lastReadTimestamp);
			if (restartsPaging) this.pageKey = result.pageKey;

			if (!changed) {
				this.#syncCache();
				return;
			}

			this.#commitMessages(messages);

			for (const m of fresh) {
				if (m.senderId === this.ourProfileId) continue;
				void this.reportRead({
					messageId: m.messageId,
					timestamp: m.timestamp,
				});
			}
		} catch (error) {
			if (this.#destroyed) return;
			console.error("Failed to reconcile messages", error);
			this.refreshFailed = true;
			if (error instanceof ConversationUnavailableError) {
				this.error = error;
			} else {
				showErrorToast({
					label: t("chat.conversation.errors.refreshFailed"),
					error,
					onRetry: () => void this.refresh(),
				});
			}
		} finally {
			this.refreshing = false;
			this.#runRequestedRefresh();
		}
	}

	#commitMessages(messages: OptimisticMessage[]): void {
		this.messages = messages;
		this.#updatePreview();
		this.#syncCache();
	}

	#runRequestedRefresh(): void {
		if (!this.#refreshRequestedSinceFetchStart) return;
		this.#refreshRequestedSinceFetchStart = false;
		void this.refresh();
	}

	retry(): void {
		if (this.#destroyed) return;
		void this.#initialLoad();
	}

	async #initialLoad(): Promise<void> {
		this.error = null;
		const cached = this.#conversations.getCachedConversation(
			this.conversationId,
		);
		if (cached) {
			this.messages = cached.messages.map(asSent);
			this.profile = cached.profile;
			this.pageKey = cached.pageKey;
			this.lastReadTimestamp = cached.lastReadTimestamp;
			this.loading = false;
			void this.#conversations.markRead(this.conversationId);
			void this.refresh();
			return;
		}
		this.loading = true;
		try {
			const result = await getConversation({
				conversationId: this.conversationId,
			});
			void this.#conversations.markRead(this.conversationId);
			if (this.#destroyed) return;
			this.messages = removeDuplicateMessages(
				result.messages.map(asSent),
			);
			this.profile = result.profile;
			this.pageKey = result.pageKey;
			this.#updatePreview(this.messages.at(0));
			this.#advanceLastRead(result.lastReadTimestamp);
			this.#syncCache();
		} catch (err) {
			if (this.#destroyed) return;
			this.error = err instanceof Error ? err : new Error(String(err));
		} finally {
			this.loading = false;
			this.#runRequestedRefresh();
		}
	}

	async loadMore({
		commit = (apply) => apply(),
	}: { commit?: (apply: () => void) => void } = {}): Promise<void> {
		const { pageKey } = this;
		if (this.loadingMore || pageKey === null) return;
		this.loadingMore = true;
		try {
			const result = await getConversation({
				conversationId: this.conversationId,
				pageKey,
			});
			if (this.#destroyed) return;
			if (this.pageKey !== pageKey) {
				this.loadingMore = false;
				return await this.loadMore({ commit });
			}
			commit(() => {
				this.messages = removeDuplicateMessages([
					...this.messages,
					...result.messages.map(asSent),
				]);
				this.pageKey = result.pageKey;
				this.loadingMore = false;
				this.#advanceLastRead(result.lastReadTimestamp);
				this.#syncCache();
			});
		} catch (error) {
			if (this.#destroyed) return;
			console.error(error);
			if (error instanceof ConversationUnavailableError) {
				this.error = error;
			} else {
				showErrorToast({
					label: t("chat.conversation.errors.loadMoreFailed"),
					error,
				});
			}
		} finally {
			this.loadingMore = false;
		}
	}

	setReplyTo(message: ApiResponseMessage): void {
		this.#conversations.drafts.setReplyTo({
			conversationId: this.conversationId,
			messageId: message.messageId,
		});
	}

	clearReplyTo(): void {
		this.#conversations.drafts.clearReplyTo(this.conversationId);
	}

	// One call per batch: the target is read once and cleared once, so every
	// message of a multi-photo reply quotes it, not just the first.
	send(drafts: MessageDraft[], { includeReply = true } = {}): void {
		if (!this.profile) return;
		const replyToMessage = includeReply ? this.replyTo : null;
		for (const draft of drafts) {
			const optimistic = pendingMessage({
				draft,
				conversationId: this.conversationId,
				senderId: this.ourProfileId,
				replyToMessage,
			});
			this.messages = removeDuplicateMessages([
				optimistic,
				...this.messages,
			]);
			this.#updatePreview(optimistic);
			void this.#deliverMessage(
				this.#deliveries.track({
					tempId: optimistic.messageId,
					draft,
					replyToMessageId: replyToMessage?.messageId,
				}),
			);
		}
		if (replyToMessage) this.clearReplyTo();
	}

	resendable(messageId: string): (() => void) | undefined {
		const failed = this.messages.find(
			(m) => m.messageId === messageId && m.status === "error",
		);
		if (!failed || !this.#deliveries.retryable(messageId)) return undefined;
		return () => {
			const delivery = this.#deliveries.retryable(messageId);
			if (delivery && failed.status === "error")
				void this.#deliverMessage(delivery);
		};
	}

	#deliverMessage(delivery: MessageDelivery): Promise<void> {
		return deliver({
			delivery,
			attempt: (again) => this.#attemptSend(again),
			stillOpen: () => !this.#destroyed,
		});
	}

	async #attemptSend({
		tempId,
		draft: { outbound },
		replyToMessageId,
	}: MessageDelivery): Promise<void> {
		if (this.#destroyed) return;
		const findOptimistic = () =>
			this.messages.find((m) => m.messageId === tempId);
		const sending = findOptimistic();
		if (!sending) return;
		sending.status = "pending";
		sending.sendError = undefined;
		try {
			const sent = await sendBeforeSuspending({
				toUserId: this.profile!.profileId,
				message: outbound,
				replyToMessageId,
				ref: tempId.replace(/^pending-/, ""),
			});
			this.#deliveries.delivered(tempId);
			if (this.#destroyed) return;
			const msg = findOptimistic();
			if (msg) {
				this.#adoptServerVersion({ message: msg, server: sent });
			} else {
				this.#syncCache();
			}
			void this.#conversations.ensureLoaded(this.conversationId);
		} catch (error) {
			const msg = findOptimistic();
			const visible = !!msg && !this.#destroyed && !this.error;
			if (msg) {
				msg.status = "error";
				msg.sendError = error;
			}
			if (
				!this.#destroyed ||
				inboxPreviews({
					conversations: this.#conversations,
					message: sending,
				})
			)
				this.#updatePreview();
			if (!visible) this.#deliveries.discard(tempId);
			throw error;
		}
	}

	#adoptServerVersion({
		message,
		server,
	}: {
		message: OptimisticMessage;
		server: ApiResponseMessage;
	}): void {
		const wasPreviewed =
			previewedMessage(this.messages)?.messageId === message.messageId;
		Object.assign(message, server, { status: "sent" as const });
		this.#resortNewestFirst();
		const isPreviewed =
			previewedMessage(this.messages)?.messageId === server.messageId;
		if (wasPreviewed || isPreviewed) this.#updatePreview();
		this.#syncCache();
	}

	#resortNewestFirst(): void {
		this.messages = removeDuplicateMessages(this.messages);
	}

	#advanceLastRead(timestamp: number | null): boolean {
		if (timestamp === null) return false;
		if (
			this.lastReadTimestamp !== null &&
			timestamp <= this.lastReadTimestamp
		)
			return false;
		this.lastReadTimestamp = timestamp;
		return true;
	}

	#syncCache(): void {
		if (!this.profile) return;
		this.#conversations.setCachedConversation({
			conversationId: this.conversationId,
			data: {
				messages: sentMessages(this.messages),
				profile: this.profile,
				pageKey: this.pageKey,
				lastReadTimestamp: this.lastReadTimestamp,
			},
		});
	}

	#updatePreview(message = previewedMessage(this.messages)) {
		this.#conversations.updatePreview({
			conversationId: this.conversationId,
			preview: previewFromMessage(message),
			timestamp: message?.timestamp ?? -1,
		});
	}

	remove(messageId: string): { revert: () => void } {
		const index = this.messages.findIndex((m) => m.messageId === messageId);
		const removed = this.messages[index];
		if (!removed) return { revert: () => {} };

		const previewed =
			previewedMessage(this.messages)?.messageId === messageId;
		this.#deliveries.discard(messageId);
		this.#removedIds.add(messageId);
		this.messages.splice(index, 1);
		if (previewed) this.#updatePreview();
		this.#syncCache();
		const conversation =
			this.messages.length === 0
				? this.#conversations.remove(this.conversationId)
				: null;

		return {
			revert: () => {
				conversation?.revert();
				this.#removedIds.delete(messageId);
				this.messages.push(removed);
				this.#resortNewestFirst();
				if (previewed) this.#updatePreview();
				this.#syncCache();
			},
		};
	}

	reportRead({
		messageId,
		timestamp,
	}: {
		messageId: string;
		timestamp: number;
	}): void {
		if (
			this.lastReadTimestamp !== null &&
			timestamp <= this.lastReadTimestamp
		)
			return;
		this.#readReceipts.push({ messageId, timestamp });
	}

	async #markRead(messageId: string): Promise<void> {
		const { revealMessageRead } = await getPreferences();
		if (!revealMessageRead) return;
		try {
			await markConversationAsRead({
				conversationId: this.conversationId,
				messageId,
			});
		} catch (error) {
			console.error(error);
			showErrorToast({
				label: t("chat.conversations.errors.markReadFailed"),
				error,
			});
		}
	}

	async reactTo({
		messageId,
		reactionType,
	}: {
		messageId: string;
		reactionType: number;
	}): Promise<void> {
		const msg = this.messages.find((m) => m.messageId === messageId);
		if (!msg) return;
		msg.reactions.push({ reactionType, profileId: this.ourProfileId });
		const optimistic = msg.reactions.at(-1);
		this.#syncCache();
		try {
			await reactToMessage({
				conversationId: this.conversationId,
				messageId,
				reactionType,
			});
		} catch (err) {
			msg.reactions = msg.reactions.filter((r) => r !== optimistic);
			if (!this.#destroyed) this.#syncCache();
			throw err;
		}
	}

	markMessageAsUnsent(messageId: string) {
		const previewed =
			previewedMessage(this.messages)?.messageId === messageId;

		const msg = this.messages.find((m) => m.messageId === messageId);
		let revert: () => void = () => {};
		if (msg) {
			const original = {
				unsent: msg.unsent,
				type: msg.type,
				body: msg.body,
			};
			msg.unsent = true;
			msg.type = "Unsent";
			msg.body = null;
			this.#syncCache();
			if (previewed) this.#updatePreview(msg);
			revert = () => {
				msg.unsent = original.unsent;
				msg.type = original.type;
				msg.body = original.body;
				this.#syncCache();
				if (previewed) this.#updatePreview(msg);
			};
		}
		return { revert };
	}
}

export const [getConversationState, setConversationState] =
	createContext<() => ConversationState>();
