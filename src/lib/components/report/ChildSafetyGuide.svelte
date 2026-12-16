<script lang="ts">
	import { Button } from "#lib/components/ui/button/index.ts";
	import Link from "#lib/components/ui/link/Link.svelte";
	import * as ResponsiveDialog from "#lib/components/ui/responsive-dialog/index.ts";
	import { t } from "#lib/i18n/index.ts";
	import {
		CHILD_SAFETY_CONTACT,
		CHILD_SAFETY_STANDARDS,
	} from "./child-safety";

	let { open = $bindable() }: { open: boolean } = $props();
</script>

<ResponsiveDialog.Root bind:open>
	<ResponsiveDialog.Content>
		<ResponsiveDialog.Header>
			<ResponsiveDialog.Title>
				{t("profile.report.childSafety.guide.title")}
			</ResponsiveDialog.Title>
			<ResponsiveDialog.Description class="sr-only">
				{t("profile.report.childSafety.guide.a11y.description")}
			</ResponsiveDialog.Description>
		</ResponsiveDialog.Header>
		<ResponsiveDialog.Body
			drawerClass="px-4"
			class="flex flex-col gap-3 text-sm"
		>
			<p>
				{t("profile.report.childSafety.guide.howTo", {
					button: t("profile.report.childSafety.button"),
				})}
			</p>
			<p class="font-semibold">
				{t("profile.report.childSafety.guide.danger")}
			</p>
			<p>
				{t("profile.report.childSafety.guide.contact")}
				<span translate="no" class="font-mono select-text"
					>{CHILD_SAFETY_CONTACT}</span
				>
			</p>
			<Link
				href={CHILD_SAFETY_STANDARDS}
				class="text-primary underline underline-offset-4"
			>
				{t("profile.report.childSafety.guide.standards")}
			</Link>
		</ResponsiveDialog.Body>
		<ResponsiveDialog.Footer>
			<Button onclick={() => (open = false)}>
				{t("profile.report.done")}
			</Button>
		</ResponsiveDialog.Footer>
	</ResponsiveDialog.Content>
</ResponsiveDialog.Root>
