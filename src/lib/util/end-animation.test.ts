import { expect, it, vi } from "vitest";

import { endAnimation } from "./end-animation";

it("reads as canceled and holds neither its handler nor its element", () => {
	const animation = {
		onfinish: vi.fn(),
		cancel: vi.fn(),
		effect: { target: document.createElement("div") },
	};

	endAnimation(animation as unknown as Animation);

	expect(animation.cancel).toHaveBeenCalledOnce();
	expect(animation.onfinish).toBeNull();
	expect(animation.effect).toBeNull();
});
