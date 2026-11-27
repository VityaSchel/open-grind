<script lang="ts">
	import { onMount } from "svelte";
	import { toast } from "svelte-sonner";

	import { showErrorToast } from "#lib/api/error-toast.ts";
	import { Button } from "#lib/components/ui/button/index.ts";
	import * as Item from "#lib/components/ui/item/index.ts";
	import Link from "#lib/components/ui/link/Link.svelte";
	import { Spinner } from "#lib/components/ui/spinner/index.ts";
	import { type PlainMessageKey, t } from "#lib/i18n/index.ts";
	import { pushFailures } from "#lib/push/error-copy.ts";
	import {
		cancelHelperPairing,
		followHelperState,
		followHelperStops,
		type HelperState,
		helperState,
		turnOffHelper,
		turnOnHelper,
	} from "#lib/push/helper.ts";

	type HelperAction = {
		run: () => Promise<HelperState>;
		label: PlainMessageKey;
		failure: PlainMessageKey | null;
	};

	let { initialState }: { initialState: HelperState } = $props();

	const HELPER_STOPPED_TOAST_ID = "push-helper-stopped";
	const NOTIFICATIONS_GUIDE =
		"https://opengrind.org/guides/notifications#ios";
	const STOPPED_KEY = "updates.push.errors.relayStoppedUnverified";

	const descriptionKeys = {
		notApplicable: "settings.notifications.helper.unavailable",
		unavailable: "settings.notifications.helper.unavailable",
		notInstalled: "settings.notifications.helper.notInstalled",
		off: "settings.notifications.helper.off",
		pairing: "settings.notifications.helper.pairing",
		paired: "settings.notifications.helper.paired",
		pairAgain: null,
		stopped: STOPPED_KEY,
	} as const satisfies Record<HelperState, PlainMessageKey | null>;

	const actions: Record<HelperState, HelperAction | null> = {
		notApplicable: null,
		unavailable: null,
		notInstalled: null,
		off: {
			run: turnOnHelper,
			label: "settings.notifications.helper.actions.turnOn",
			failure: pushFailures.enableFastMode,
		},
		pairing: {
			run: cancelHelperPairing,
			label: "common.actions.cancel",
			failure: null,
		},
		paired: {
			run: turnOffHelper,
			label: "settings.notifications.helper.actions.turnOff",
			failure: null,
		},
		pairAgain: {
			run: turnOnHelper,
			label: "settings.notifications.helper.actions.pairAgain",
			failure: pushFailures.enableFastMode,
		},
		stopped: {
			run: turnOnHelper,
			label: "settings.notifications.helper.actions.turnOnAgain",
			failure: pushFailures.enableFastMode,
		},
	};

	let shown = $derived(initialState);
	let running = $state(false);

	const description = $derived(descriptionKeys[shown]);
	const action = $derived(actions[shown]);

	onMount(() => {
		const stopFollowingState = followHelperState((next) => {
			shown = next;
		});
		const stopFollowingStops = followHelperStops(() => {
			toast.error(t(STOPPED_KEY), { id: HELPER_STOPPED_TOAST_ID });
		});
		return () => {
			stopFollowingState();
			stopFollowingStops();
		};
	});

	async function perform({ run, failure }: HelperAction): Promise<void> {
		if (running) return;
		running = true;
		try {
			shown = await run();
		} catch (error) {
			showErrorToast({
				label: failure === null ? undefined : t(failure),
				error,
			});
			shown = await helperState().catch(() => shown);
		} finally {
			running = false;
		}
	}
</script>

<Item.Root variant="outline">
	<Item.Content>
		<Item.Title>{t("settings.notifications.helper.title")}</Item.Title>
		{#if description !== null}
			<Item.Description class="line-clamp-none text-wrap">
				{t(description)}
				{#if shown === "notInstalled"}
					<Link href={NOTIFICATIONS_GUIDE} class="text-primary">
						{t("common.actions.learnMore")}
					</Link>
				{/if}
			</Item.Description>
		{/if}
	</Item.Content>
	{#if action !== null}
		<Item.Actions>
			{#if shown === "pairing" && !running}
				<Spinner class="text-muted-foreground" aria-hidden="true" />
			{/if}
			<Button
				variant="outline"
				size="sm"
				disabled={running}
				aria-busy={running}
				onclick={() => void perform(action)}
			>
				{#if running}
					<Spinner aria-hidden="true" />
				{/if}
				{t(action.label)}
			</Button>
		</Item.Actions>
	{/if}
</Item.Root>
