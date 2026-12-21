import { createRawSnippet, mount, unmount } from "svelte";
import { expect, it, vi } from "vitest";

import ScrollJumpButton from "#lib/components/shared/ScrollJumpButton.svelte";

class RecordedAnimation {
	static readonly all: RecordedAnimation[] = [];

	currentTime = 0;
	effect: unknown = {};
	onfinish: (() => void) | null = null;
	canceled = false;

	constructor() {
		RecordedAnimation.all.push(this);
		queueMicrotask(() => this.onfinish?.());
	}

	cancel() {
		this.canceled = true;
	}
}

it("leaves no handler that reaches a component on the delay animation of a transition", async () => {
	vi.spyOn(Element.prototype, "animate").mockImplementation(
		() => new RecordedAnimation() as unknown as Animation,
	);
	const onclick = vi.fn();
	const button = mount(ScrollJumpButton, {
		target: document.body,
		intro: true,
		props: {
			label: "Jump",
			onclick,
			children: createRawSnippet(() => ({ render: () => "<i></i>" })),
		},
	});
	await vi.waitFor(() => expect(RecordedAnimation.all).toHaveLength(2));

	const [delay] = RecordedAnimation.all;
	expect(delay?.canceled).toBe(true);
	expect(delay?.onfinish).toBeNull();

	await unmount(button);
});
