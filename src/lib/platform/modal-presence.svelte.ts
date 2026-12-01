import { SvelteSet } from "svelte/reactivity";

const modals = new SvelteSet<symbol>();

export function registerModal(): () => void {
	const modal = Symbol("modal");
	modals.add(modal);
	return () => {
		modals.delete(modal);
	};
}

export function modalShowing(): boolean {
	return modals.size > 0;
}
