// @vitest-environment jsdom

import { beforeEach, describe, expect, it, vi } from "vitest";

import { appear, EXPO_OUT } from "./appear";

type Played = { keyframes: Keyframe[]; options: KeyframeAnimationOptions };

let element: HTMLElement;
let played: Played[];
let canceled: number;

beforeEach(() => {
	element = document.createElement("div");
	document.body.replaceChildren(element);
	played = [];
	canceled = 0;
	element.animate = vi.fn((keyframes, options) => {
		played.push({
			keyframes: keyframes as Keyframe[],
			options: options as KeyframeAnimationOptions,
		});
		return { cancel: () => canceled++ } as unknown as Animation;
	});
});

const fading = { duration: () => 150, easing: EXPO_OUT };

describe("appear", () => {
	it("plays nothing before it is asked to", () => {
		appear(element, fading);
		expect(played).toEqual([]);
	});

	it("fades in at once from nothing, with the easing on the first keyframe", () => {
		appear(element, fading)({ direction: "in" });
		expect(played).toEqual([
			{
				keyframes: [{ opacity: 0, easing: EXPO_OUT }, { opacity: 1 }],
				options: { duration: 150, fill: "none" },
			},
		]);
	});

	it("fades out at once from what it shows and stays away", () => {
		element.style.opacity = "1";
		appear(element, fading)({ direction: "out" });
		expect(played).toEqual([
			{
				keyframes: [{ opacity: 1, easing: EXPO_OUT }, { opacity: 0 }],
				options: { duration: 150, fill: "forwards" },
			},
		]);
	});

	it("holds the element for as long as it plays and leaves the styles alone", () => {
		expect(appear(element, fading)({ direction: "out" })).toEqual({
			duration: 150,
		});
	});

	it("goes back from where it was interrupted", () => {
		appear(element, fading)({ direction: "in" });
		element.style.opacity = "0.4";
		appear(element, fading)({ direction: "out" });
		element.style.opacity = "0.25";
		appear(element, fading)({ direction: "in" });

		expect(played.map(({ keyframes }) => keyframes[0]!.opacity)).toEqual([
			0, 0.4, 0.25,
		]);
		expect(played.map(({ keyframes }) => keyframes[1]!.opacity)).toEqual([
			1, 0, 1,
		]);
		expect(canceled).toBe(2);
	});

	it("scales with the fade when asked to", () => {
		const growing = {
			...fading,
			hidden: () => ({ opacity: 0, scale: 0.5 }),
		};
		appear(element, growing)({ direction: "in" });
		vi.spyOn(window, "getComputedStyle").mockReturnValueOnce({
			opacity: "0.5",
			scale: "0.75",
		} as CSSStyleDeclaration);
		appear(element, growing)({ direction: "out" });

		expect(played.map(({ keyframes }) => keyframes)).toEqual([
			[
				{ opacity: 0, scale: 0.5, easing: EXPO_OUT },
				{ opacity: 1, scale: 1 },
			],
			[
				{ opacity: 0.5, scale: 0.75, easing: EXPO_OUT },
				{ opacity: 0, scale: 0.5 },
			],
		]);
	});

	it("reads its length and its hidden look when it plays", () => {
		let ms = 400;
		let scale: number | undefined = 0.5;
		const transition = appear(element, {
			duration: () => ms,
			easing: EXPO_OUT,
			hidden: () => ({ opacity: 0, ...(scale && { scale }) }),
		});
		ms = 100;
		scale = undefined;

		expect(transition({ direction: "in" })).toEqual({ duration: 100 });
		expect(played[0]!.keyframes[0]).toEqual({
			opacity: 0,
			easing: EXPO_OUT,
		});
	});

	it("asks for its length in the direction it plays", () => {
		const transition = appear(element, {
			duration: (direction) => (direction === "in" ? 0 : 150),
			easing: EXPO_OUT,
		});

		expect(transition({ direction: "in" })).toEqual({ duration: 0 });
		expect(transition({ direction: "out" })).toEqual({ duration: 150 });
	});

	it("keeps elements apart", () => {
		const other = element.cloneNode() as HTMLElement;
		other.animate = (...args) => element.animate(...args);
		appear(element, fading)({ direction: "in" });
		appear(other, fading)({ direction: "in" });
		expect(canceled).toBe(0);
		expect(played[1]!.keyframes[0]!.opacity).toBe(0);
	});
});
