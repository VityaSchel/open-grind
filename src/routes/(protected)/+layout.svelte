<script lang="ts">
	import { onMount } from "svelte";

	import CommandCenter from "#lib/components/command-center/CommandCenter.svelte";
	import RefreshAnnouncements from "#lib/components/feedback/refresh/RefreshAnnouncements.svelte";
	import { trackScreenSnapshots } from "#lib/components/navigation/stack/screen-snapshots.svelte.ts";
	import ScreenStack from "#lib/components/navigation/stack/ScreenStack.svelte";
	import ChildSafetyBar from "#lib/components/report/ChildSafetyBar.svelte";
	import MediaDropOverlay from "#lib/components/shared/MediaDropOverlay.svelte";
	import { restoreStrandedLocation } from "#lib/entitlements/honduras-hold.ts";
	import { reopenAfterDisguiseRestart } from "#lib/platform/disguise.svelte.ts";
	import { listenForKeyboardMedia } from "#lib/platform/keyboard-media.svelte.ts";
	import { listenForMedia } from "#lib/platform/media-intake.svelte.ts";
	import { startOnlineHeartbeat } from "#lib/presence/online-heartbeat.ts";
	import { guardDeletedPages } from "#lib/util/deleted-pages.ts";
	import { retryBrokenMediaWhenOnline } from "#lib/util/media-retry-signals.ts";
	import { settingsTrail } from "./(navbar)/settings/(subpage)/subpage-routes";

	let { children }: { children: import("svelte").Snippet } = $props();

	guardDeletedPages();
	trackScreenSnapshots();

	$effect(() => startOnlineHeartbeat());
	$effect(() => retryBrokenMediaWhenOnline());
	$effect(() => listenForMedia());
	$effect(() => listenForKeyboardMedia());

	onMount(() => {
		restoreStrandedLocation().catch((error: unknown) => {
			console.error("Could not move back from Honduras", error);
		});
		reopenAfterDisguiseRestart({ trail: settingsTrail }).catch(
			(error: unknown) => {
				console.error(
					"Could not reopen the discreet icon settings",
					error,
				);
			},
		);
	});
</script>

<ScreenStack>
	{@render children()}
</ScreenStack>
<CommandCenter />
<ChildSafetyBar />
<MediaDropOverlay />
<RefreshAnnouncements />
