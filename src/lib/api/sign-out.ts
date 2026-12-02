import { listen } from "@tauri-apps/api/event";
import { goto } from "$app/navigation";
import z from "zod";

import { clearAccountCaches } from "#lib/api/account-caches.ts";
import { signedInProfileId } from "#lib/api/current-session.ts";
import { callMethod } from "#lib/api/methods.ts";
import { clearAccountPreferences } from "#lib/app-data/preferences.svelte.ts";
import { inboxLastViewed } from "#lib/chat/inbox-last-viewed.svelte.ts";
import { tapsLastViewed } from "#lib/interest/taps-last-viewed.ts";
import {
	deletePushToken,
	dropRelayOrphans,
	fastModeOptions,
	fcmServiceInstalled,
	forgetRelay,
	pushAvailableHere,
	setNotificationsEnabled,
} from "#lib/push/index.ts";
import { now } from "#lib/util/clock.ts";

const HIDDEN_ACCOUNT_EVENT = "auth:release-hidden-account";

const hiddenAccountRequestSchema = z.object({
	id: z.int().nonnegative(),
	phase: z.enum(["release", "clear"]),
	remainingMs: z.int().nonnegative(),
});

type HiddenAccountRequest = z.infer<typeof hiddenAccountRequestSchema>;

const releases = new Set<() => Promise<void>>();

export function onSignOut(release: () => Promise<void>): void {
	releases.add(release);
}

type SignedInAccount = { profileId: number | null };

export async function signOut({
	destination = "/auth/sign-in",
	endedSessionOf,
}: {
	destination?: string;
	endedSessionOf?: SignedInAccount;
} = {}): Promise<void> {
	if (endedSessionOf && (await anotherAccountSignedIn(endedSessionOf)))
		return;
	await releaseAccount();
	if (!(await endSession(endedSessionOf))) return;
	await goto(destination);
	await clearAccountState();
}

async function anotherAccountSignedIn({
	profileId,
}: SignedInAccount): Promise<boolean> {
	const current = await signedInProfileId().catch(() => null);
	return current !== null && current !== profileId;
}

export function startHiddenAccountWatch(): Promise<() => void> {
	if (__DEMO__) return Promise.resolve(() => {});
	return listen(HIDDEN_ACCOUNT_EVENT, ({ payload }) => {
		const request = hiddenAccountRequestSchema.safeParse(payload);
		if (!request.success) {
			console.error("[auth] unexpected hidden account request", payload);
			return;
		}
		void releaseHiddenAccount(request.data);
	});
}

async function releaseHiddenAccount({
	id,
	phase,
	remainingMs,
}: HiddenAccountRequest): Promise<void> {
	const until = now() + remainingMs;
	switch (phase) {
		case "release":
			await releaseAccount({ until });
			break;
		case "clear":
			await clearAccountState({ until });
			break;
	}
	await callMethod("hidden_account_released", { id }).catch(
		(error: unknown) => {
			console.error("Failed to report the hidden account", error);
		},
	);
}

async function releaseAccount({
	until = Number.POSITIVE_INFINITY,
}: { until?: number } = {}): Promise<void> {
	for (const release of releases) {
		if (now() >= until) return;
		try {
			await release();
		} catch (error) {
			console.error("Failed to release a signed-in resource", error);
		}
	}
}

async function endSession(
	account: SignedInAccount | undefined,
): Promise<boolean> {
	try {
		return await (account
			? callMethod("sign_out", { ifSignedInAs: account })
			: callMethod("sign_out"));
	} catch (error) {
		console.error(error);
		return true;
	}
}

export async function clearAccountState({
	until = Number.POSITIVE_INFINITY,
}: { until?: number } = {}): Promise<void> {
	for (const marker of [inboxLastViewed, tapsLastViewed])
		marker.clearStored();
	clearAccountCaches();

	const pushHere = !__DEMO__ && pushAvailableHere();
	if (pushHere && now() < until) await stopAccountPush();

	if (now() >= until) return;
	try {
		await clearAccountPreferences();
	} catch (error) {
		console.error(error);
	}

	if (pushHere && now() < until) await deleteAccountPushToken();
}

async function stopAccountPush(): Promise<void> {
	await setNotificationsEnabled(false).catch((error: unknown) => {
		console.error("Failed to stop notifications for this account", error);
	});

	if (fastModeOptions().includes("relay")) {
		await forgetRelay().catch((error: unknown) => {
			console.error("Failed to forget the fcm-relay pairing", error);
		});
		await dropUndeletableRelayOrphans().catch((error: unknown) => {
			console.error(
				"Failed to drop the leftover fcm-relay tokens",
				error,
			);
		});
	}
}

async function deleteAccountPushToken(): Promise<void> {
	if (!(await fcmServiceInstalled())) return;
	await deletePushToken().catch((error: unknown) => {
		console.error("Failed to unregister push notifications", error);
	});
}

async function dropUndeletableRelayOrphans(): Promise<void> {
	if (await aSessionMayRemain()) return;
	await dropRelayOrphans();
}

async function aSessionMayRemain(): Promise<boolean> {
	try {
		return (await signedInProfileId()) !== null;
	} catch {
		return true;
	}
}
