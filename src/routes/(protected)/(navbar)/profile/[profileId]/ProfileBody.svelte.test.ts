// @vitest-environment jsdom

import { render, within } from "@testing-library/svelte";
import { describe, expect, it } from "vitest";

import {
	HealthPractice,
	HivStatus,
	LookingFor,
	type Profile,
	Tribe,
	Vaccine,
} from "#lib/model/users/profiles.ts";
import { fullProfile, OUR_ID } from "./pager/profile-pager-test-helpers";
import { ProfileState } from "./profile-state.svelte";
import ProfileBody from "./ProfileBody.svelte";

const PROFILE_ID = 100001;

function renderBody(overrides: Partial<Profile>): HTMLElement {
	const profile = { ...fullProfile({ profileId: PROFILE_ID }), ...overrides };
	const profileState = new ProfileState({
		profileId: profile.profileId,
		ourProfileId: OUR_ID,
		fetched: { profile, note: null },
	});
	return render(ProfileBody, { props: { profileState } }).container;
}

function renderedFields(overrides: Partial<Profile>): string[] {
	return [
		...renderBody(overrides).querySelectorAll("[data-slot=profile-field]"),
	].map((field) => field.textContent.replace(/\s+/g, " ").trim());
}

describe("ProfileBody", () => {
	it("lists the tribes the profile is into first among its expectations", () => {
		const fields = renderedFields({
			tribesImInto: [Tribe.Bear, Tribe.Otter],
			lookingFor: [LookingFor.Chat],
		});

		const imInto = fields.indexOf("I’m Into Bear, Otter");
		expect(imInto).toBeGreaterThanOrEqual(0);
		expect(fields[imInto + 1]).toBe("Looking For Chat");
	});

	it("lists vaccinations between the last test and health practices", () => {
		const fields = renderedFields({
			hivStatus: HivStatus.Negative,
			lastTestedDate: Date.UTC(2026, 8, 15),
			vaccines: [Vaccine.COVID19, Vaccine.Meningitis],
			sexualHealth: [HealthPractice.Condoms],
		});

		const vaccinated = fields.indexOf(
			"Vaccinated For COVID-19, Meningitis",
		);
		expect(vaccinated).toBeGreaterThanOrEqual(0);
		expect(fields[vaccinated - 1]).toMatch(/^Last Tested /);
		expect(fields[vaccinated + 1]).toMatch(/^Health Practices /);
	});

	it("shows the Right Now status in the status row before the New badge", () => {
		const container = renderBody({ rightNow: "HOSTING", isNew: true });

		const row = container.querySelector("[data-slot=profile-status-row]");
		const badges = [
			...(row?.querySelectorAll(
				"[data-slot=profile-right-now-badge], [data-slot=new-badge]",
			) ?? []),
		].map((badge) => badge.textContent.trim());
		expect(badges).toEqual(["Hosting", "New"]);
	});

	it("marks a visiting profile with an airplane in the status row", () => {
		const container = renderBody({ isVisiting: true });

		const row = container.querySelector<HTMLElement>(
			"[data-slot=profile-status-row]",
		);
		expect(row && within(row).queryByTitle("Visiting")).not.toBeNull();
	});

	it("ends with the creation date estimated from the profile ID and a link to how it is estimated", () => {
		const container = renderBody({ profileId: 937_355_213 });

		const estimate = container.querySelector<HTMLElement>(
			"[data-slot=profile-creation-estimate]",
		);
		expect(estimate?.parentElement?.lastElementChild).toBe(estimate);
		expect(estimate?.textContent.trim()).toBe(
			"Profile created around November 8, 2026",
		);
		expect(
			estimate &&
				within(estimate)
					.getByRole("link", { name: "Learn more" })
					.getAttribute("href"),
		).toBe(
			"https://opengrind.org/guides/features/approximate-account-creation-date",
		);
	});
});
