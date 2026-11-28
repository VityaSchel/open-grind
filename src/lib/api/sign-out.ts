import { goto } from "$app/navigation";

import { clearAccountCaches } from "#lib/api/account-caches.ts";
import {
	signedInProfileId,
	signedInProfileIdSnapshot,
} from "#lib/api/current-session.ts";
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

const releases = new Set<() => Promise<void>>();

export function onSignOut(release: () => Promise<void>): void {
	releases.add(release);
}

export async function signOut({
	destination = "/auth/sign-in",
	sessionEnded = false,
}: { destination?: string; sessionEnded?: boolean } = {}): Promise<void> {
	const account = sessionEnded
		? { profileId: signedInProfileIdSnapshot() }
		: undefined;
	if (account && (await anotherAccountSignedIn(account))) return;
	for (const release of releases) {
		try {
			await release();
		} catch (error) {
			console.error("Failed to release a signed-in resource", error);
		}
	}

	if (!(await endSession(account))) return;
	await goto(destination);
	await clearAccountState();
}

async function anotherAccountSignedIn({
	profileId,
}: {
	profileId: number | null;
}): Promise<boolean> {
	const current = await signedInProfileId().catch(() => null);
	return current !== null && current !== profileId;
}

async function endSession(
	account: { profileId: number | null } | undefined,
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

export async function clearAccountState(): Promise<void> {
	for (const marker of [inboxLastViewed, tapsLastViewed])
		marker.clearStored();
	clearAccountCaches();

	if (!__DEMO__ && pushAvailableHere()) {
		await setNotificationsEnabled(false).catch((error: unknown) => {
			console.error(
				"Failed to stop notifications for this account",
				error,
			);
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

		if (await fcmServiceInstalled()) {
			await deletePushToken().catch((error: unknown) => {
				console.error("Failed to unregister push notifications", error);
			});
		}
	}

	try {
		await clearAccountPreferences();
	} catch (error) {
		console.error(error);
	}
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
