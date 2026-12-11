import { createDetached } from "#lib/util/detached.svelte.ts";

const resets = new Set<() => void>();

let epoch = 0;

export function registerAccountCache({ reset }: { reset: () => void }): void {
	resets.add(reset);
}

export function accountScoped<T extends { destroy(): unknown }>(
	create: (profileId: number) => T,
): (profileId: number) => T {
	let cached: { profileId: number; value: T; release: () => void } | null =
		null;
	const drop = () => {
		const dropped = cached;
		cached = null;
		void dropped?.value.destroy();
		dropped?.release();
	};
	registerAccountCache({ reset: drop });
	return (profileId) => {
		if (cached?.profileId === profileId) return cached.value;
		drop();
		cached = { profileId, ...createDetached(() => create(profileId)) };
		return cached.value;
	};
}

export function accountEpoch(): number {
	return epoch;
}

export function isAccountEpochCurrent(captured: number): boolean {
	return captured === epoch;
}

export function clearAccountCaches(): void {
	epoch += 1;
	for (const reset of resets) {
		try {
			reset();
		} catch (error) {
			console.error("Account cache reset failed", error);
		}
	}
}
