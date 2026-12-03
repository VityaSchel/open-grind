<script lang="ts">
	import QuestionIcon from "phosphor-svelte/lib/QuestionIcon";

	import { buttonVariants } from "#lib/components/ui/button/index.ts";
	import Link from "#lib/components/ui/link/Link.svelte";
	import { formatDate } from "#lib/i18n/format.ts";
	import { t } from "#lib/i18n/index.ts";
	import { now } from "#lib/util/clock.ts";
	import { cn } from "#lib/util/utils.ts";
	import { estimateCreationTime } from "./creation-estimate";

	let { profileId }: { profileId: number } = $props();

	const CREATION_ESTIMATE_GUIDE =
		"https://opengrind.org/guides/features/approximate-account-creation-date";

	const created = $derived(estimateCreationTime({ profileId, now: now() }));
</script>

<p
	data-slot="profile-creation-estimate"
	class="flex items-center justify-center gap-1 pt-10 pb-3 text-sm text-muted-foreground"
>
	{t("profile.creationEstimate", {
		date: formatDate({ date: created, preset: "dayMonthYear" }),
	})}
	<Link
		href={CREATION_ESTIMATE_GUIDE}
		class={cn(
			buttonVariants({ variant: "ghost", size: "icon-xs" }),
			"size-7",
		)}
		aria-label={t("common.actions.learnMore")}
	>
		<QuestionIcon class="size-3.5" />
	</Link>
</p>
