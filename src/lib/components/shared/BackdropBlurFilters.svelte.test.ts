import { render } from "@testing-library/svelte";
import { readFileSync } from "node:fs";
import { expect, it } from "vitest";

import BackdropBlurFilters from "./BackdropBlurFilters.svelte";

it("defines every photo blur filter the stylesheet points at", () => {
	const { container } = render(BackdropBlurFilters);
	const defined = [...container.querySelectorAll("filter")].map(
		({ id }) => id,
	);
	const layout = readFileSync("src/layout.css", "utf8");
	const used = [...layout.matchAll(/url\(#(photo-blur-[\w-]+)\)/g)].map(
		([, id]) => id,
	);

	expect(used).not.toHaveLength(0);
	expect(defined).toEqual(expect.arrayContaining(used));
	expect(used).toEqual(expect.arrayContaining(defined));
});
