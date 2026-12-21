import type { TransitionConfig } from "svelte/transition";

import { endAnimation } from "./end-animation";

export const EXPO_OUT = "cubic-bezier(0.16, 1, 0.3, 1)";
export const CUBIC_OUT = "cubic-bezier(0.33, 1, 0.68, 1)";

type Look = { opacity: number; scale?: number };

type Played = { direction: "in" | "out" };

const playing = new WeakMap<Element, Animation>();

function currentLook({
	element,
	like,
}: {
	element: Element;
	like: Look;
}): Look {
	const { opacity, scale } = getComputedStyle(element);
	return like.scale === undefined
		? { opacity: Number(opacity) }
		: { opacity: Number(opacity), scale: Number.parseFloat(scale) || 1 };
}

export function appear(
	element: Element,
	{
		duration,
		easing,
		hidden = () => ({ opacity: 0 }),
	}: {
		duration: (direction: Played["direction"]) => number;
		easing: string;
		hidden?: () => Look;
	},
) {
	return ({ direction }: Played = { direction: "in" }): TransitionConfig => {
		const away = hidden();
		const here = { ...away, opacity: 1, ...(away.scale && { scale: 1 }) };
		const before = playing.get(element);
		const from =
			direction === "in" && before === undefined
				? away
				: currentLook({ element, like: away });
		if (before) endAnimation(before);
		const ms = duration(direction);
		const animation = element.animate(
			[{ ...from, easing }, direction === "in" ? here : away],
			{ duration: ms, fill: direction === "in" ? "none" : "forwards" },
		);
		playing.set(element, animation);
		return { duration: ms };
	};
}
