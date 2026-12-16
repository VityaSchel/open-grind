<script lang="ts">
	import ShieldWarningIcon from "phosphor-svelte/lib/ShieldWarningIcon";
	import type { ClassValue } from "svelte/elements";

	import { Button } from "#lib/components/ui/button/index.ts";
	import { t } from "#lib/i18n/index.ts";

	let {
		onclick,
		class: className,
	}: { onclick: () => void; class?: ClassValue } = $props();
</script>

<Button
	data-slot="child-safety-report"
	variant="destructive"
	size="lg"
	class={[
		"h-auto min-h-14 w-full bg-destructive py-3 text-lg font-bold whitespace-normal text-black hover:bg-destructive/90 dark:bg-destructive dark:hover:bg-destructive/90",
		className,
	]}
	{onclick}
>
	<ShieldWarningIcon weight="fill" class="size-6 shrink-0" />
	{t("profile.report.childSafety.button")}
</Button>
