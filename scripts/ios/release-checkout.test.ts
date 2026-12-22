import { describe, expect, it } from "vitest";

import { uploadBlocker } from "./release-checkout";

const released = {
	version: "0.1.0-rc.3",
	head: "1ac825895aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
	tagged: "1ac825895aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
	changes: "",
};

describe("uploadBlocker", () => {
	it("lets an unchanged checkout of the version's tag upload", () => {
		expect(uploadBlocker(released)).toBeNull();
	});

	it("stops a version without a tag, such as main's -dev version", () => {
		expect(
			uploadBlocker({
				...released,
				version: "0.1.0-rc.3-dev",
				tagged: null,
			}),
		).toBe("there is no tag v0.1.0-rc.3-dev");
	});

	it("stops a commit other than the tagged one", () => {
		expect(
			uploadBlocker({
				...released,
				head: "c45d7cc15bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
			}),
		).toBe("v0.1.0-rc.3 is 1ac825895 and c45d7cc15 is checked out");
	});

	it("stops a changed checkout and names the changes", () => {
		expect(uploadBlocker({ ...released, changes: " M package.json" })).toBe(
			"the checkout has changes:\n M package.json",
		);
	});
});
