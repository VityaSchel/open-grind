<script lang="ts">
	import { formatDate } from "#lib/i18n/format.ts";
	import { t } from "#lib/i18n/index.ts";
	import { relayStatus } from "#lib/push/index.ts";

	const MS_PER_SECOND = 1000;

	const raisedAt = relayStatus()
		.then(({ alarmRaisedAt }) => alarmRaisedAt)
		.catch(() => null);
</script>

{#await raisedAt then seconds}
	{#if seconds !== null}
		<p
			data-slot="relay-alarm-notice"
			class="pt-4 text-sm text-balance text-muted-foreground"
		>
			{t("settings.notifications.consent.alarm", {
				date: formatDate({
					date: seconds * MS_PER_SECOND,
					preset: "monthDayYear",
				}),
			})}
		</p>
	{/if}
{/await}
