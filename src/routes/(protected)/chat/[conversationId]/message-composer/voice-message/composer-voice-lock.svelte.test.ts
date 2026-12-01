// @vitest-environment jsdom

import { prefersReducedMotion } from "svelte/motion";
import {
	afterEach,
	beforeEach,
	describe,
	expect,
	it,
	onTestFinished,
	vi,
} from "vitest";

import { runBackGestureHandlers } from "#lib/platform/back-gesture-event.svelte.ts";
import { conversations } from "./composer-voice-mocks-test-helpers";
import {
	cancelButton,
	emit,
	find,
	holdMicrophone,
	InstantAnimation,
	openComposer,
	pauseBetweenPresses,
	pendingStart,
	pressWith,
	settle,
	shown,
	talk,
	tapMicrophone,
	useComposer,
} from "./composer-voice-test-helpers";
import {
	AXIS_RETURN_PX,
	AXIS_SLOP_PX,
	LOCK_DRAG_PX,
	LOCK_TRAVEL_PX,
} from "./voice-drag";

vi.mock(
	"$app/navigation",
	async () =>
		(await import("./composer-voice-mocks-test-helpers")).navigation,
);
vi.mock(
	"svelte-sonner",
	async () => (await import("./composer-voice-mocks-test-helpers")).sonner,
);
vi.mock(
	"#lib/haptics.ts",
	async () => (await import("./composer-voice-mocks-test-helpers")).haptics,
);
vi.mock(
	"#lib/platform/voice-recorder.ts",
	async () => (await import("./composer-voice-mocks-test-helpers")).voice,
);
vi.mock(
	"#lib/chat/conversations-context.svelte.ts",
	async () =>
		(await import("./composer-voice-mocks-test-helpers"))
			.conversationsContext,
);
vi.mock(
	"../send-media/send-media-offer.svelte",
	async () =>
		(await import("./composer-voice-mocks-test-helpers")).sendMediaOffer,
);
vi.mock(
	"../../conversation-state.svelte",
	async () =>
		(await import("./composer-voice-mocks-test-helpers")).conversationState,
);
vi.mock("../composer-sheets-state.svelte", async (importOriginal) => ({
	...(await importOriginal<
		typeof import("../composer-sheets-state.svelte")
	>()),
	getComposerSheets: (await import("./composer-voice-mocks-test-helpers"))
		.getComposerSheets,
}));
vi.mock(
	"#lib/platform/gesture-exclusion.ts",
	async () => (await import("./composer-voice-mocks-test-helpers")).exclusion,
);
vi.mock("@floating-ui/dom", async (importOriginal) => ({
	...(await importOriginal<typeof import("@floating-ui/dom")>()),
	autoUpdate: () => () => {},
}));

useComposer();

const HINT = '[data-slot="voice-lock-hint"]';
const CLOSE_MS = 150;
const LOCKED_MS = 1000;

const hint = () => {
	const { dataset, style } = find(HINT);
	return { state: dataset.state, height: style.height };
};
const risen = () => {
	const { transform } = find(HINT).parentElement!.style;
	const [, y] = /, (-?\d+)px\)$/.exec(transform)!;
	return microphoneY - Number(y);
};
let microphoneY = 700;
const microphoneAt = (y: number) => {
	microphoneY = y;
	vi.spyOn(Element.prototype, "getBoundingClientRect").mockReturnValue(
		new DOMRect(330, y - 22, 44, 44),
	);
};
const wait = async (ms: number) => {
	await vi.advanceTimersByTimeAsync(ms);
	await settle();
};

beforeEach(() => {
	microphoneAt(700);
	vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(44);
});

afterEach(() => {
	vi.restoreAllMocks();
});

describe("the lock hint", () => {
	it("stands open above a held microphone, for the eyes only", async () => {
		openComposer();
		expect(shown(HINT)).toBe(false);

		await holdMicrophone();

		expect(hint()).toEqual({ state: "unlocked", height: "52px" });
		expect(find(HINT).closest('[aria-hidden="true"]')).not.toBeNull();
		expect(find(HINT).closest(".pointer-events-none")).not.toBeNull();
	});

	it("waits for the recording to show", async () => {
		const { resolve } = pendingStart();
		openComposer();

		await holdMicrophone();
		expect(shown(HINT)).toBe(false);
		resolve({ kind: "ready" });
		await settle();

		expect(shown(HINT)).toBe(true);
	});

	it("closes with the finger and opens again when it goes back", async () => {
		openComposer();
		const thumb = await holdMicrophone();

		thumb.move({ dy: -AXIS_SLOP_PX });
		await settle();
		expect(hint().height).toBe("52px");
		thumb.move({ dy: -(AXIS_SLOP_PX + LOCK_TRAVEL_PX / 2) });
		await settle();
		expect(hint().height).toBe("42px");
		thumb.move({ dy: 0 });
		await settle();

		expect(hint()).toEqual({ state: "unlocked", height: "52px" });
	});

	it("confirms a lock for a second", async () => {
		openComposer();
		const thumb = await holdMicrophone();

		thumb.move({ dy: -LOCK_DRAG_PX / 2 });
		thumb.move({ dy: -LOCK_DRAG_PX });
		await wait(CLOSE_MS / 3);
		const closing = Number.parseFloat(hint().height);
		expect(closing).toBeGreaterThan(32);
		expect(closing).toBeLessThan(52);
		await wait(CLOSE_MS);
		expect(hint()).toEqual({ state: "locked", height: "32px" });
		await wait(LOCKED_MS - 2 * CLOSE_MS - 100);
		expect(shown(HINT)).toBe(true);
		await wait(200);

		expect(shown(HINT)).toBe(false);
		expect(shown('[data-slot="voice-recorder"]')).toBe(true);
	});

	it("stays away from a recording that a tap started locked", async () => {
		openComposer();
		const seen: boolean[] = [];

		await tapMicrophone();
		for (let waited = 0; waited <= LOCKED_MS; waited += 100) {
			seen.push(shown(HINT));
			await wait(100);
		}

		expect(seen).not.toContain(true);
	});

	it("stays away when the lock came before the microphone was ready", async () => {
		const { resolve } = pendingStart();
		openComposer();
		const thumb = await holdMicrophone();

		thumb.move({ dy: -LOCK_DRAG_PX });
		resolve({ kind: "ready" });
		await settle();

		expect(shown('[data-slot="voice-recorder"]')).toBe(true);
		expect(shown(HINT)).toBe(false);
	});

	it("leaves once the finger slides and returns when it is back", async () => {
		openComposer();
		const thumb = await holdMicrophone();

		thumb.move({ dx: -(AXIS_SLOP_PX + 1) });
		await settle();
		expect(shown(HINT)).toBe(false);
		thumb.move({ dx: -AXIS_RETURN_PX });
		await settle();

		expect(hint()).toEqual({ state: "unlocked", height: "52px" });
	});

	it("rises with the finger and stays up for the confirmation", async () => {
		openComposer();
		const thumb = await holdMicrophone();
		const heights: number[] = [];

		for (const dy of [0, -7, -AXIS_SLOP_PX, -40, -59, -30, 40, -59]) {
			thumb.move({ dy });
			await settle();
			heights.push(risen());
		}
		expect(heights).toEqual([0, 7, AXIS_SLOP_PX, 40, 59, 30, 0, 59]);
		thumb.move({ dy: -LOCK_DRAG_PX - 40 });
		thumb.up();
		await wait(CLOSE_MS);

		expect(hint()).toEqual({ state: "locked", height: "32px" });
		expect(risen()).toBe(LOCK_DRAG_PX);
	});

	it("leaves from where it was when the finger slides or lifts", async () => {
		openComposer();
		const thumb = await holdMicrophone();
		await talk();
		Element.prototype.animate = () =>
			({ onfinish: null, cancel: () => {} }) as unknown as Animation;

		thumb.move({ dy: -15 });
		await settle();
		thumb.move({ dx: -60, dy: -40 });
		await settle();
		expect(risen()).toBe(15);
		thumb.up({ dx: -60, dy: -40 });
		await settle();

		expect(risen()).toBe(15);
	});

	it("starts the next recording at the bottom again", async () => {
		openComposer();
		const thumb = await holdMicrophone();
		thumb.move({ dy: -LOCK_DRAG_PX });
		thumb.up();
		await settle();
		await pressWith({ target: cancelButton(), pointerId: 4 });
		await pauseBetweenPresses();

		await holdMicrophone();

		expect(risen()).toBe(0);
	});

	it("stops below the top of a low screen", async () => {
		microphoneAt(130);
		openComposer();
		const thumb = await holdMicrophone();

		thumb.move({ dy: -50 });
		await settle();

		expect(risen()).toBe(130 - (33 + 12 + 52) - 8);
	});

	it("keeps its top and its lock in one place while it closes", async () => {
		openComposer();
		const thumb = await holdMicrophone();
		const { top, bottom } = find(HINT).style;
		expect(top).toMatch(/^-\d+px$/);
		expect(bottom).toBe("");

		thumb.move({ dy: -(AXIS_SLOP_PX + LOCK_TRAVEL_PX / 2) });
		await settle();
		expect(find(HINT).style.top).toBe(top);
		thumb.move({ dy: -LOCK_DRAG_PX });
		await wait(CLOSE_MS);

		expect(hint()).toEqual({ state: "locked", height: "32px" });
		expect(find(HINT).style.top).toBe(top);
	});

	it("shrinks away instead of just vanishing", async () => {
		openComposer();
		await holdMicrophone();
		await talk();
		const played: Keyframe[][] = [];
		Element.prototype.animate = function (keyframes) {
			if (this.matches(HINT)) played.push(keyframes as Keyframe[]);
			return new InstantAnimation() as unknown as Animation;
		};

		runBackGestureHandlers();
		await settle();

		const leaving = played.find((keyframes) => keyframes.length > 0)!;
		expect(leaving.at(-1)).toEqual({ opacity: 0, scale: 0.5 });
	});

	it("only fades away for someone who prefers reduced motion", async () => {
		Object.defineProperty(prefersReducedMotion, "current", {
			configurable: true,
			get: () => true,
		});
		onTestFinished(() => {
			Reflect.deleteProperty(prefersReducedMotion, "current");
		});
		openComposer();
		await holdMicrophone();
		await talk();
		const played: Keyframe[][] = [];
		Element.prototype.animate = function (keyframes) {
			if (this.matches(HINT)) played.push(keyframes as Keyframe[]);
			return new InstantAnimation() as unknown as Animation;
		};

		runBackGestureHandlers();
		await settle();

		const leaving = played.find((keyframes) => keyframes.length > 0)!;
		expect(leaving.at(-1)).toEqual({ opacity: 0 });
	});

	it.each([
		["sent", (thumb: { up: () => void }) => thumb.up()],
		["discarded", () => runBackGestureHandlers()],
		[
			"ended by the recorder",
			() => emit({ type: "ended", reason: "deviceLost" }),
		],
	])("leaves with a recording that is %s", async (_how, end) => {
		openComposer();
		const thumb = await holdMicrophone();
		await talk();

		await Promise.resolve(end(thumb));
		await settle();

		expect(shown(HINT)).toBe(false);
	});

	it("keeps its shape while it leaves", async () => {
		openComposer();
		const thumb = await holdMicrophone();
		await talk();
		thumb.move({ dy: -(AXIS_SLOP_PX + LOCK_TRAVEL_PX / 2) });
		await settle();
		Element.prototype.animate = () =>
			({ onfinish: null, cancel: () => {} }) as unknown as Animation;

		thumb.up({ dy: -(AXIS_SLOP_PX + LOCK_TRAVEL_PX / 2) });
		await settle();

		expect(hint()).toEqual({ state: "unlocked", height: "42px" });
	});

	it("starts over with the next held recording", async () => {
		openComposer();
		const thumb = await holdMicrophone();
		thumb.move({ dy: -LOCK_DRAG_PX });
		thumb.up();
		await wait(LOCKED_MS);
		await pressWith({ target: cancelButton(), pointerId: 4 });
		await pauseBetweenPresses();

		await holdMicrophone();

		expect(hint()).toEqual({ state: "unlocked", height: "52px" });
	});

	it("gives every lock its whole second", async () => {
		openComposer();
		for (const waits of [LOCKED_MS, LOCKED_MS - 200, LOCKED_MS - 200]) {
			const thumb = await holdMicrophone();
			thumb.move({ dy: -LOCK_DRAG_PX });
			thumb.up();
			await settle();
			expect(hint().state).toBe("locked");
			await wait(waits);
			expect(shown(HINT)).toBe(waits < LOCKED_MS);
			await pressWith({ target: cancelButton(), pointerId: 4 });
			await pauseBetweenPresses();
		}
	});

	it("stays away from a tap after a held recording", async () => {
		openComposer();
		const thumb = await holdMicrophone();
		await talk();
		thumb.up();
		await pauseBetweenPresses();

		await tapMicrophone();

		expect(shown(HINT)).toBe(false);
	});

	it("shrinks away even when the next conversation has a draft", async () => {
		conversations.drafts!.save({ conversationId: "b:2", text: "draft" });
		const { change } = openComposer();
		const thumb = await holdMicrophone();
		thumb.move({ dy: -LOCK_DRAG_PX });
		thumb.up();
		await settle();
		Element.prototype.animate = () =>
			({ onfinish: null, cancel: () => {} }) as unknown as Animation;

		await change({ conversationId: "b:2" });

		expect(shown('[data-slot="voice-recorder"]')).toBe(false);
		expect(shown(HINT)).toBe(true);
	});

	it("closes at once for someone who prefers reduced motion", async () => {
		Object.defineProperty(prefersReducedMotion, "current", {
			configurable: true,
			get: () => true,
		});
		onTestFinished(() => {
			Reflect.deleteProperty(prefersReducedMotion, "current");
		});
		openComposer();
		const thumb = await holdMicrophone();

		thumb.move({ dy: -LOCK_DRAG_PX });
		await settle();

		expect(hint()).toEqual({ state: "locked", height: "32px" });
	});
});
