// @vitest-environment jsdom

import { prefersReducedMotion } from "svelte/motion";
import { describe, expect, it, onTestFinished, vi } from "vitest";

import {
	emit,
	find,
	holdMicrophone,
	InstantAnimation,
	MICROPHONE,
	openComposer,
	pauseBetweenPresses,
	pendingStart,
	pressWith,
	RECORDER,
	recorder,
	settle,
	shown,
	talk,
	tapMicrophone,
	useComposer,
} from "./composer-voice-test-helpers";
import { AXIS_SLOP_PX, CANCEL_TRAVEL_PX } from "./voice-drag";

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

describe("the circle", () => {
	function recordRecorderAnimations() {
		const played: Keyframe[][] = [];
		Element.prototype.animate = function (keyframes) {
			if (this.matches(RECORDER)) played.push(keyframes as Keyframe[]);
			return new InstantAnimation() as unknown as Animation;
		};
		return {
			growth: () => played.filter(([first]) => first?.scale),
			catchUp: () =>
				played.filter(
					([first]) => first?.translate && !first.transform,
				),
			motions: () =>
				played.filter(
					([first]) =>
						first?.scale || first?.translate || first?.transform,
				),
			exitPlaces: () =>
				(played.findLast(([first]) => first?.transform) ?? []).map(
					({ translate, transform }) => `${translate} ${transform}`,
				),
		};
	}

	const halfway = { dx: -(AXIS_SLOP_PX + CANCEL_TRAVEL_PX / 2) };

	it("grows from the microphone without holding the finger's drag back", async () => {
		const played = recordRecorderAnimations();
		openComposer();

		const thumb = await holdMicrophone();

		expect(played.growth()).toEqual([
			[
				{ scale: 1 / 1.5 },
				{ scale: 1, offset: 0.5 },
				{ scale: 0.9, offset: 0.75 },
				{ scale: 1 },
			],
		]);
		expect(played.catchUp()).toEqual([]);
		thumb.move(halfway);
		await settle();
		expect(recorder().style.translate).toBe("-90px");
	});

	it("leaves the microphone for a finger that slid before it could show", async () => {
		const { resolve } = pendingStart();
		const played = recordRecorderAnimations();
		openComposer();
		const thumb = await holdMicrophone();
		thumb.move(halfway);

		resolve({ kind: "ready" });
		await settle();

		expect(recorder().style.translate).toBe("-90px");
		expect(played.growth()).toEqual([
			[
				{ scale: 1 / 1.3 },
				{ scale: 1, offset: 0.5 },
				{ scale: 0.9, offset: 0.75 },
				{ scale: 1 },
			],
		]);
		expect(played.catchUp()).toEqual([
			[
				{ translate: "90px", easing: expect.any(String) },
				{ translate: "0px" },
			],
		]);
	});

	it("travels with the finger toward the start while shrinking", async () => {
		openComposer();

		const thumb = await holdMicrophone();
		expect(recorder().style.transform).toContain("scale(1.5)");

		thumb.move(halfway);
		await settle();
		expect(recorder().style.translate).toBe(`-${CANCEL_TRAVEL_PX / 2}px`);
		expect(recorder().style.transform).toBe("scale(1.3)");
	});

	it("leaves from where the finger let go of it", async () => {
		openComposer();
		const thumb = await holdMicrophone();
		thumb.move(halfway);
		await talk();
		const played = recordRecorderAnimations();

		thumb.up(halfway);
		await settle();

		expect(played.exitPlaces()).toEqual([
			"-90px scale(1.3)",
			"-90px scale(1.65)",
			"0px scale(1)",
		]);
	});

	it("leaves from the microphone when the recording before it was let go elsewhere", async () => {
		openComposer();
		const thumb = await holdMicrophone();
		await talk();
		thumb.move(halfway);
		thumb.up(halfway);
		await pauseBetweenPresses();

		await tapMicrophone();
		await talk();
		const played = recordRecorderAnimations();
		await pressWith({ target: recorder(), pointerId: 3 });

		expect(played.exitPlaces()).toEqual([
			"0px scale(1.5)",
			"0px scale(1.65)",
			"0px scale(1)",
		]);
	});

	it("glides home from under the finger when the recording is full", async () => {
		openComposer();
		const thumb = await holdMicrophone();
		thumb.move(halfway);
		await talk();
		const played = recordRecorderAnimations();

		await emit({ type: "limit" });

		expect(played.motions()).toEqual([
			[
				{ translate: "-90px", easing: expect.any(String) },
				{ translate: "0px" },
			],
			[{ scale: 1.3 / 1.5, easing: expect.any(String) }, { scale: 1 }],
		]);
		expect(recorder().style.translate).toBe("0px");
		expect(recorder().style.transform).toBe("scale(1.5)");
	});

	it("stays where it is when a recording that was not dragged is full", async () => {
		openComposer();
		await holdMicrophone();
		await talk();
		const played = recordRecorderAnimations();

		await emit({ type: "limit" });

		expect(played.motions()).toEqual([]);
	});

	it("is home at once for someone who prefers reduced motion", async () => {
		Object.defineProperty(prefersReducedMotion, "current", {
			configurable: true,
			get: () => true,
		});
		onTestFinished(() => {
			Reflect.deleteProperty(prefersReducedMotion, "current");
		});
		openComposer();
		const thumb = await holdMicrophone();
		thumb.move(halfway);
		await talk();
		const played = recordRecorderAnimations();

		await emit({ type: "limit" });

		expect(played.motions()).toEqual([]);
		expect(recorder().style.translate).toBe("0px");
	});

	it("swaps its icons with the exit, not more slowly than it", async () => {
		openComposer();
		await tapMicrophone();
		await talk();
		const lengths: unknown[] = [];
		Element.prototype.animate = function (keyframes, options) {
			const icon = this.parentElement?.matches(RECORDER);
			if (icon && this.querySelector("svg") && keyframes?.length)
				lengths.push((options as KeyframeAnimationOptions).duration);
			return new InstantAnimation() as unknown as Animation;
		};

		await pressWith({ target: recorder(), pointerId: 3 });

		expect(lengths).toEqual([100, 100]);
	});

	it("only fades for someone who prefers reduced motion", async () => {
		Object.defineProperty(prefersReducedMotion, "current", {
			configurable: true,
			get: () => true,
		});
		const played = recordRecorderAnimations();
		openComposer();

		await tapMicrophone();
		await talk();
		await pressWith({ target: recorder(), pointerId: 3 });

		expect(played.motions()).toEqual([]);
		expect(shown(RECORDER)).toBe(false);
		Reflect.deleteProperty(prefersReducedMotion, "current");
	});

	it("plays its exit even when text is typed meanwhile", async () => {
		const { textarea } = openComposer();
		await tapMicrophone();
		await talk();
		Element.prototype.animate = () =>
			({ onfinish: null, cancel: () => {} }) as unknown as Animation;

		await pressWith({ target: recorder(), pointerId: 3 });
		textarea.value = "typed";
		textarea.dispatchEvent(new InputEvent("input", { bubbles: true }));
		await settle();

		expect(textarea.value).toBe("typed");
		expect(shown(RECORDER)).toBe(true);
		expect(shown(MICROPHONE)).toBe(true);
		expect(shown('[aria-label="Send message"]')).toBe(false);
	});

	it("stays until its exit has played, with the microphone hidden behind it", async () => {
		openComposer();
		const triggerState = () =>
			find('[data-slot="voice-message-trigger"]').dataset.state;
		expect(triggerState()).toBe("visible");
		await tapMicrophone();
		await talk();
		const exits: { onfinish: (() => void) | null }[] = [];
		Element.prototype.animate = () => {
			const exit = { onfinish: null, cancel: () => {} };
			exits.push(exit);
			return exit as unknown as Animation;
		};

		await pressWith({ target: recorder(), pointerId: 3 });
		expect(shown(RECORDER)).toBe(true);
		expect(triggerState()).toBe("covered");

		for (const exit of exits) exit.onfinish?.();
		await settle();
		expect(shown(RECORDER)).toBe(false);
		expect(triggerState()).toBe("visible");
	});
});
