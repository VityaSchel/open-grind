// @vitest-environment jsdom

import { render, screen } from "@testing-library/svelte";
import { beforeEach, expect, it, vi } from "vitest";

const getTagsMock = vi.hoisted(() => vi.fn());
vi.mock("#lib/api/users/tags.ts", () => ({ getTags: getTagsMock }));

import ProfileTags from "./ProfileTags.svelte";

beforeEach(() => vi.resetAllMocks());

it("shows each tag in the language Grindr answered in", async () => {
	getTagsMock.mockResolvedValue([
		{
			language: "fr",
			categoryCollection: [
				{
					text: "Fétiches",
					possessiveText: null,
					tags: [{ tagId: 438, text: "aisselles", key: "pits" }],
				},
			],
		},
	]);
	render(ProfileTags, { props: { tags: ["pits", "retired tag"] } });

	expect(await screen.findByText("aisselles")).toBeTruthy();
	expect(screen.queryByText("pits")).toBeNull();
	expect(screen.getByText("retired tag")).toBeTruthy();
});

it("shows the tag keys when the list cannot be loaded", async () => {
	const logged = vi.spyOn(console, "error").mockImplementation(() => {});
	getTagsMock.mockRejectedValue(new Error("offline"));
	render(ProfileTags, { props: { tags: ["pits"] } });

	await vi.waitFor(() => expect(logged).toHaveBeenCalled());
	expect(screen.getByText("pits")).toBeTruthy();
});
