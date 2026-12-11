import { flushSync } from "svelte";
import { describe, expect, it } from "vitest";

import { accountScoped, clearAccountCaches } from "./account-caches";

class Counter {
	count = $state(0);
	doubled = $derived(this.count * 2);
	destroyed = false;

	destroy(): void {
		this.destroyed = true;
	}
}

function readInScreen(getCounter: (profileId: number) => Counter): {
	counter: Counter;
	seen: number[];
	leave: () => void;
} {
	const seen: number[] = [];
	let counter!: Counter;
	const leave = $effect.root(() => {
		counter = getCounter(1);
		$effect(() => {
			seen.push(counter.doubled);
		});
	});
	flushSync();
	return { counter, seen, leave };
}

describe("account-scoped state", () => {
	it("keeps its deriveds updating after the screen that created it is gone", () => {
		const getCounter = accountScoped(() => new Counter());
		readInScreen(getCounter).leave();

		const second = readInScreen(getCounter);
		second.counter.count = 3;
		flushSync();

		expect(second.seen).toEqual([0, 6]);
		second.leave();
	});

	it("is destroyed and made anew after a sign-out", () => {
		const getCounter = accountScoped(() => new Counter());
		const before = getCounter(1);

		clearAccountCaches();

		expect(before.destroyed).toBe(true);
		expect(getCounter(1)).not.toBe(before);
	});
});
