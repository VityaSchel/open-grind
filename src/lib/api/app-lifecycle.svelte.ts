import { invoke } from "@tauri-apps/api/core";

import { callMethod } from "#lib/api/methods.ts";
import { currentPlatform, isMobilePlatform } from "#lib/platform/os.ts";
import { withDeadline } from "#lib/util/deadline.ts";
import { Generation } from "#lib/util/generation.ts";

export const UNFINISHED_PATIENCE_MS = 10_000;

class AppLifecycle {
	active = $state(true);
	#pending: Promise<void> | null = null;
	#deactivatesBy: number | null = null;
	readonly #unfinished = new Set<Promise<unknown>>();
	readonly #changes = new Generation();

	constructor() {
		if (typeof document === "undefined") return;
		document.addEventListener("visibilitychange", () => {
			if (!isMobilePlatform()) return;
			if (document.visibilityState === "hidden")
				void this.#allowSuspensionAfter(this.deactivate());
			else void this.activate();
		});
	}

	start(): void {
		if (!isMobilePlatform()) return;
		if (document.visibilityState === "hidden") this.active = false;
		else void this.#tellNative({ active: true });
	}

	activate(): Promise<void> {
		return this.#set(true);
	}

	deactivate(): Promise<void> {
		return this.#set(false);
	}

	finishBeforeSuspending(work: Promise<unknown>): void {
		this.#unfinished.add(work);
		const finished = () => this.#unfinished.delete(work);
		void work.then(finished, finished);
	}

	#set(active: boolean): Promise<void> {
		if (this.active === active) return this.#pending ?? Promise.resolve();
		this.active = active;
		const change = this.#changes.next();
		const pending = (
			active
				? this.#activateNow(change)
				: this.#deactivateOnceFinished(change)
		).finally(() => {
			if (this.#pending === pending) this.#pending = null;
		});
		this.#pending = pending;
		return pending;
	}

	async #activateNow(change: number): Promise<void> {
		const deactivatesBy = this.#deactivatesBy;
		this.#deactivatesBy = null;
		if (deactivatesBy !== null && Date.now() >= deactivatesBy) {
			await this.#tellNative({ active: false });
			if (this.#changes.isStale(change)) return;
		}
		await this.#tellNative({ active: true });
	}

	async #deactivateOnceFinished(change: number): Promise<void> {
		if (this.#unfinished.size > 0) {
			this.#deactivatesBy = Date.now() + UNFINISHED_PATIENCE_MS;
			await withDeadline({
				work: () => Promise.allSettled(this.#unfinished),
				ms: UNFINISHED_PATIENCE_MS,
			}).catch(() => {});
			if (this.#changes.isStale(change)) return;
			this.#deactivatesBy = null;
		}
		await this.#tellNative({ active: false });
	}

	async #tellNative({ active }: { active: boolean }): Promise<void> {
		try {
			await callMethod("set_app_active", { active });
		} catch (error) {
			console.error("[lifecycle] set_app_active failed", error);
		}
	}

	async #allowSuspensionAfter(deactivation: Promise<void>): Promise<void> {
		const change = this.#changes.current;
		switch (currentPlatform()) {
			case "ios":
				await Promise.allSettled([deactivation, ...this.#unfinished]);
				if (this.#changes.isStale(change)) return;
				await invoke("allow_suspension").catch((error: unknown) => {
					console.error("[lifecycle] allow_suspension failed", error);
				});
				return;
			case "android":
			case "linux":
			case "macos":
			case "windows":
				return;
		}
	}
}

export const appLifecycle = new AppLifecycle();
