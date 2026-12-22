import { cleanup, fireEvent, render } from "@testing-library/svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const lightbox = vi.hoisted(() => ({
	openLightbox: vi.fn(() => Promise.resolve()),
}));
const messagesApi = vi.hoisted(() => ({ getSingleMessage: vi.fn() }));
const errorToast = vi.hoisted(() => ({ showErrorToast: vi.fn() }));

vi.mock("#lib/util/photoswipe/index.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/util/photoswipe/index.ts")>()),
	...lightbox,
}));
vi.mock("#lib/util/media-dimensions.ts", async (importOriginal) => ({
	...(await importOriginal<typeof import("#lib/util/media-dimensions.ts")>()),
	measureImage: () => Promise.resolve({ width: 96, height: 96 }),
}));
vi.mock("#lib/api/error-toast.ts", () => errorToast);
vi.mock("#lib/api/messaging/messages.ts", async (importOriginal) => ({
	...(await importOriginal<
		typeof import("#lib/api/messaging/messages.ts")
	>()),
	...messagesApi,
}));

import { apiResponseMessageSchema } from "#lib/model/messaging/messages.ts";
import { resetPlatform, runningOn } from "#lib/test/platform.ts";
import { pointerEvent } from "#lib/test/pointer.ts";
import Message from "./Message.svelte";

const EXPIRING_PHOTO = '[data-slot="expiring-image-message"]';

function photoMessage(body: Record<string, unknown> = {}) {
	return apiResponseMessageSchema.parse({
		messageId: "m1",
		conversationId: "100001:100002",
		senderId: 100002,
		timestamp: 1_700_000_000_000,
		type: "ExpiringImage",
		body: {
			mediaId: 900_003,
			url: "https://cdns.grindr.com/images/chat/expiring.jpg",
			width: 96,
			height: 96,
			duration: 10_000,
			viewsRemaining: 1,
			expiresAt: null,
			viewed: false,
			...body,
		},
	});
}

function renderExpiringPhoto({
	onReply,
	onReact,
}: { onReply?: () => void; onReact?: (reactionId: number) => void } = {}) {
	return render(Message, {
		props: {
			message: photoMessage(),
			isOut: false,
			isRead: null,
			indexInStack: 0,
			stackLength: 1,
			onReply,
			onReact,
		},
	});
}

function expiringPhoto(container: HTMLElement): HTMLElement {
	const photo = container.querySelector<HTMLElement>(EXPIRING_PHOTO);
	if (photo === null) throw new Error("Missing expiring photo");
	return photo;
}

beforeEach(() => {
	runningOn("windows");
});

afterEach(() => {
	cleanup();
	vi.clearAllMocks();
	resetPlatform();
});

describe("expiring photo message", () => {
	it("leaves a double click on the photo out of replying to the message", async () => {
		const onReply = vi.fn();
		const { container } = renderExpiringPhoto({ onReply });

		await fireEvent.dblClick(expiringPhoto(container));

		expect(onReply).not.toHaveBeenCalled();
	});

	it("spends one view when a refresh replaces the message while the photo loads", async () => {
		const answer = Promise.withResolvers<{ message: unknown }>();
		messagesApi.getSingleMessage
			.mockReturnValueOnce(answer.promise)
			.mockResolvedValue({ message: photoMessage({ url: null }) });
		const { container, rerender } = renderExpiringPhoto();

		await fireEvent.click(expiringPhoto(container));
		await rerender({
			message: photoMessage({ viewsRemaining: 0, viewed: true }),
		});
		answer.resolve({ message: photoMessage() });

		await vi.waitFor(() =>
			expect(lightbox.openLightbox).toHaveBeenCalledOnce(),
		);
		expect(messagesApi.getSingleMessage).toHaveBeenCalledOnce();
	});

	it("toasts when the photo fails to load, but not after the chat is closed", async () => {
		vi.spyOn(console, "error").mockImplementation(() => {});
		messagesApi.getSingleMessage.mockRejectedValueOnce(
			new Error("offline"),
		);
		const { container, unmount } = renderExpiringPhoto();
		await fireEvent.click(expiringPhoto(container));
		await vi.waitFor(() =>
			expect(errorToast.showErrorToast).toHaveBeenCalledOnce(),
		);

		const answer = Promise.withResolvers<never>();
		messagesApi.getSingleMessage.mockReturnValueOnce(answer.promise);
		await fireEvent.click(expiringPhoto(container));
		expect(messagesApi.getSingleMessage).toHaveBeenCalledTimes(2);
		unmount();
		answer.reject(new Error("offline"));
		await new Promise((resolve) => setTimeout(resolve));

		expect(errorToast.showErrorToast).toHaveBeenCalledOnce();
	});

	it("still reacts to a double tap on the photo", () => {
		runningOn("android");
		const onReply = vi.fn();
		const onReact = vi.fn();
		const { container } = renderExpiringPhoto({ onReply, onReact });
		const photo = expiringPhoto(container);

		for (let tap = 0; tap < 2; tap += 1) {
			photo.dispatchEvent(pointerEvent("pointerdown"));
			photo.dispatchEvent(pointerEvent("pointerup"));
		}
		photo.dispatchEvent(
			new MouseEvent("dblclick", { bubbles: true, cancelable: true }),
		);

		expect(onReact).toHaveBeenCalledExactlyOnceWith(1);
		expect(onReply).not.toHaveBeenCalled();
	});
});
