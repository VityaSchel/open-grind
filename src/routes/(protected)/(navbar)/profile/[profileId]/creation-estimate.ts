const knownCreations = [
	{ created: new Date("2009-04-01T05:20Z"), profileId: 0 },
	{ created: new Date("2010-09-21"), profileId: 1_000_000 },
	{ created: new Date("2016-05-11"), profileId: 35_512_000 },
	{ created: new Date("2017-08-04"), profileId: 132_076_000 },
	{ created: new Date("2019-01-03T20:37:09Z"), profileId: 201_948_000 },
	{ created: new Date("2021-04-16"), profileId: 351_220_000 },
	{ created: new Date("2021-11-05T22:13:05Z"), profileId: 390_338_000 },
	{ created: new Date("2021-11-26T21:51Z"), profileId: 394_800_000 },
	{ created: new Date("2023-04-02"), profileId: 505_225_000 },
	{ created: new Date("2024-06-01"), profileId: 630_495_000 },
	{ created: new Date("2024-06-03"), profileId: 634_942_000 },
	{ created: new Date("2024-10-26T13:44Z"), profileId: 699_724_000 },
	{ created: new Date("2024-11-30T17:10Z"), profileId: 710_609_000 },
	{ created: new Date("2024-12-04T21:51Z"), profileId: 711_676_000 },
	{ created: new Date("2024-12-26T16:17Z"), profileId: 718_934_000 },
	{ created: new Date("2025-01-28T12:03Z"), profileId: 730_248_000 },
	{ created: new Date("2025-02-09"), profileId: 733_779_000 },
	{ created: new Date("2025-03-10"), profileId: 744_008_000 },
	{ created: new Date("2026-02-17"), profileId: 852_121_000 },
	{ created: new Date("2026-03-08"), profileId: 858_050_000 },
	{ created: new Date("2026-05-18"), profileId: 880_216_000 },
	{ created: new Date("2026-11-08"), profileId: 937_213_782 },
	{ created: new Date("2026-11-09"), profileId: 937_496_644 },
	{ created: new Date("2026-11-15T21:25:06.933Z"), profileId: 939_737_202 },
].map(({ created, profileId }) => ({ time: created.getTime(), profileId }));

export function estimateCreationTime({
	profileId,
	now,
}: {
	profileId: number;
	now: number;
}): number {
	const next = knownCreations.findIndex(
		(known) => known.profileId >= profileId,
	);
	const end = next === -1 ? knownCreations.length - 1 : Math.max(next, 1);
	const from = knownCreations[end - 1]!;
	const to = knownCreations[end]!;
	const msPerId = (to.time - from.time) / (to.profileId - from.profileId);
	return Math.min(from.time + (profileId - from.profileId) * msPerId, now);
}
