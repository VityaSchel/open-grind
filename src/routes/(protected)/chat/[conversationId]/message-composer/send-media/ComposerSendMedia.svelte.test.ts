// @vitest-environment jsdom

import { cleanup, render } from "@testing-library/svelte";
import { flushSync } from "svelte";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const { invokeMock, toastError, offer, keyboard } = vi.hoisted(() => ({
	invokeMock: vi.fn(),
	toastError: vi.fn(),
	offer: vi.fn(),
	keyboard: { emit: null as ((event: { payload: unknown }) => void) | null },
}));
const composer = $state({
	conversationId: "a:1",
	disabled: false,
	recording: false,
});

vi.mock("@tauri-apps/api/core", async (importOriginal) => ({
	...(await importOriginal<typeof import("@tauri-apps/api/core")>()),
	invoke: invokeMock,
}));
vi.mock("@tauri-apps/api/event", () => ({
	listen: (event: string, handler: (event: { payload: unknown }) => void) => {
		if (event === "keyboard-media") keyboard.emit = handler;
		return Promise.resolve(() => {});
	},
}));
vi.mock("svelte-sonner", () => ({ toast: { error: toastError } }));
vi.mock("../message-composer-context.svelte", () => ({
	getMessageComposerContext: () => () => composer,
}));
vi.mock("./send-media-offer.svelte", () => ({
	getSendMediaOffer: () => ({ lend: () => {}, offer }),
}));

import { listenForKeyboardMedia } from "#lib/platform/keyboard-media.svelte.ts";
import {
	listenForMedia,
	mediaDrop,
} from "#lib/platform/media-intake.svelte.ts";
import { runningOn } from "#lib/test/platform.ts";
import ComposerSendMedia from "./ComposerSendMedia.svelte";

const teardowns: (() => void)[] = [];

const photo = () =>
	new File([new Uint8Array(3)], "photo.png", { type: "image/png" });

function set(changes: Partial<typeof composer>) {
	Object.assign(composer, changes);
	flushSync();
}

function paste(): Event {
	const event = new Event("paste", { bubbles: true, cancelable: true });
	Object.defineProperty(event, "clipboardData", {
		value: { files: [photo()] },
	});
	document.body.dispatchEvent(event);
	return event;
}

function drag(type: "dragenter" | "dragleave" | "drop") {
	const files = [photo()];
	const event = new Event(type, { bubbles: true, cancelable: true });
	Object.defineProperty(event, "dataTransfer", {
		value: {
			types: ["Files"],
			files,
			items: files.map((file) => ({ kind: "file", type: file.type })),
			dropEffect: "none",
		},
	});
	window.dispatchEvent(event);
}

function insertFromKeyboard() {
	keyboard.emit?.({ payload: { id: "kb-1", mimeType: "image/gif" } });
}

const discarded = () =>
	invokeMock.mock.calls
		.filter(([command]) => command === "discard_staged_media")
		.map(([, args]) => args as unknown);

beforeEach(() => {
	invokeMock.mockReset().mockResolvedValue("staged-1");
	toastError.mockReset();
	offer.mockReset();
	runningOn("android");
	set({ disabled: false, recording: false });
	teardowns.push(listenForMedia(), listenForKeyboardMedia());
	render(ComposerSendMedia);
	flushSync();
});

afterEach(() => {
	cleanup();
	for (const teardown of teardowns.splice(0)) teardown();
});

describe("a composer that is free", () => {
	it("takes what is pasted", async () => {
		expect(paste().defaultPrevented).toBe(true);
		await vi.waitFor(() => expect(offer).toHaveBeenCalledOnce());
	});

	it("takes what is dropped, announcing it before", async () => {
		drag("dragenter");
		expect(mediaDrop.label).not.toBeNull();

		drag("drop");
		await vi.waitFor(() => expect(offer).toHaveBeenCalledOnce());
	});

	it("takes what the keyboard inserts", () => {
		insertFromKeyboard();

		expect(offer).toHaveBeenCalledOnce();
		expect(discarded()).toEqual([]);
	});
});

describe("a composer that is recording", () => {
	beforeEach(() => set({ recording: true }));

	it("leaves a paste alone", async () => {
		expect(paste().defaultPrevented).toBe(false);
		await new Promise((resolve) => setTimeout(resolve));

		expect(offer).not.toHaveBeenCalled();
		expect(invokeMock).not.toHaveBeenCalled();
	});

	it("shows no drop target and takes no drop", async () => {
		drag("dragenter");
		expect(mediaDrop.label).toBeNull();

		drag("drop");
		await new Promise((resolve) => setTimeout(resolve));
		expect(offer).not.toHaveBeenCalled();
		expect(invokeMock).not.toHaveBeenCalled();
	});

	it("takes a drop target away that was already showing", () => {
		set({ recording: false });
		drag("dragenter");
		expect(mediaDrop.label).not.toBeNull();

		set({ recording: true });

		expect(mediaDrop.label).toBeNull();
		drag("dragleave");
	});

	it("drops what the keyboard inserts without a word", async () => {
		insertFromKeyboard();

		await vi.waitFor(() => expect(discarded()).toEqual([{ id: "kb-1" }]));
		expect(offer).not.toHaveBeenCalled();
		expect(toastError).not.toHaveBeenCalled();
	});

	it("takes media again once it is over", () => {
		set({ recording: false });

		insertFromKeyboard();

		expect(offer).toHaveBeenCalledOnce();
	});
});

describe("a composer that is disabled", () => {
	it("takes neither a paste nor a drop", () => {
		set({ disabled: true });

		expect(paste().defaultPrevented).toBe(false);
		drag("dragenter");
		expect(mediaDrop.label).toBeNull();
		drag("dragleave");
	});

	it.each([false, true])(
		"has the keyboard's insert refused aloud (recording: %s)",
		(recording) => {
			set({ disabled: true, recording });

			insertFromKeyboard();

			expect(offer).not.toHaveBeenCalled();
			expect(toastError).toHaveBeenCalledWith(
				"Stickers can only be sent in a chat",
			);
		},
	);
});
