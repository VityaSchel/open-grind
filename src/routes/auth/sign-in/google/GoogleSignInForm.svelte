<script lang="ts">
	import { page } from "$app/state";
	import { toast } from "svelte-sonner";

	import {
		googleHandoffState,
		googleSignInMode,
	} from "#lib/api/google-handoff-state.svelte.ts";
	import { callMethod } from "#lib/api/methods.ts";
	import {
		companionDisabled,
		companionRefused,
		companionUnavailable,
		companionUntrusted,
		disabledCompanionMessage,
		finishSignIn,
		refusedCompanionMessage,
		reportSignInFailure,
		reportSignInFlowFailure,
		untrustedCompanionMessage,
	} from "#lib/api/sign-in.ts";
	import { Button } from "#lib/components/ui/button/index.ts";
	import * as Card from "#lib/components/ui/card/index.ts";
	import { Label } from "#lib/components/ui/label/index.ts";
	import Link from "#lib/components/ui/link/Link.svelte";
	import { Spinner } from "#lib/components/ui/spinner/index.ts";
	import { Textarea } from "#lib/components/ui/textarea/index.ts";
	import { t } from "#lib/i18n/index.ts";
	import Rich from "#lib/i18n/Rich.svelte";
	import { openExternalLink } from "#lib/platform/link-opener.ts";
	import { isPlayBuild } from "#lib/platform/store.ts";
	import {
		addonActivity,
		addonInstallerAvailable,
		addonPublishedHere,
		addonUpdates,
	} from "#lib/updates/addon.svelte.ts";
	import { installedFromFdroid } from "#lib/updates/capability.svelte.ts";
	import {
		getInstalledVersion,
		GOOGLE_OAUTH_COMPONENT,
	} from "#lib/updates/index.ts";
	import {
		GOOGLE_OAUTH_EXTENSION_INSTALL,
		manualInstallHref,
	} from "#lib/updates/manual-install.ts";
	import {
		googleSignInView,
		installButton,
		stageAwaitsUser,
	} from "./google-sign-in-view";

	const companionHref = manualInstallHref(GOOGLE_OAUTH_COMPONENT);
	const mode = googleSignInMode();
	const automated = mode === "companion";

	let token = $state("");
	let submitting = $state(false);
	let continuing = $state(false);
	let starting = $state(false);
	let pasting = $state(page.url.searchParams.has("paste"));
	let installed = $state(false);
	let launchFailed = $state(false);
	let probes = 0;
	let answered = 0;

	const view = $derived(
		googleSignInView({
			mode,
			pasting,
			installed: installed && !launchFailed,
		}),
	);
	const install = $derived(
		installButton({ stage: addonActivity.stage, starting }),
	);

	$effect(() => {
		void addonActivity.installs;
		launchFailed = false;
		void probeInstalled();
	});

	async function probeInstalled(): Promise<boolean> {
		if (!automated) return false;
		const probe = ++probes;
		const presence = await getInstalledVersion(GOOGLE_OAUTH_COMPONENT).then(
			(version) => (version === null ? "absent" : "present"),
			() => "unknown",
		);
		if (probe > answered) {
			answered = probe;
			installed = presence === "present";
			if (presence === "absent" && stageAwaitsUser(addonActivity.stage)) {
				await addonUpdates.withdrawUpdate();
			}
		}
		return installed;
	}

	async function installCompanion() {
		if (starting) return;
		starting = true;
		try {
			if (!launchFailed && (await probeInstalled())) {
				void continueSignIn();
			} else if (
				addonInstallerAvailable() &&
				(await addonPublishedHere(GOOGLE_OAUTH_COMPONENT))
			) {
				await addonUpdates.installNow();
			} else {
				openExternalLink(companionHref);
			}
		} finally {
			starting = false;
		}
	}

	async function continueSignIn() {
		if (continuing) return;
		continuing = true;
		try {
			finishSignIn(await callMethod("sign_in_with_google"));
		} catch (error) {
			reportSignInFailure({
				error,
				onAuthFailure: (message) => {
					if (message === companionUnavailable) {
						launchFailed = true;
						toast.error(
							t("auth.signIn.companion.errors.unavailable"),
						);
						return true;
					}
					if (message === companionDisabled) {
						toast.error(disabledCompanionMessage());
						return true;
					}
					if (message === companionUntrusted) {
						toast.error(untrustedCompanionMessage());
						pasting = true;
						return true;
					}
					if (message === companionRefused) {
						toast.error(refusedCompanionMessage());
						pasting = true;
						return true;
					}
					return reportSignInFlowFailure({
						message,
						provider: "Google",
					});
				},
			});
		} finally {
			continuing = false;
		}
	}
</script>

<svelte:document
	onvisibilitychange={() => {
		if (document.visibilityState !== "visible") return;
		launchFailed = false;
		void probeInstalled();
	}}
/>

{#snippet companionLink(text: string)}
	<Link
		href={companionHref}
		class="font-medium text-primary underline underline-offset-2"
	>
		{text}
	</Link>
{/snippet}

{#snippet extensionLink(text: string)}
	<Link
		href={GOOGLE_OAUTH_EXTENSION_INSTALL}
		class="font-medium text-primary underline underline-offset-2"
	>
		{text}
	</Link>
{/snippet}

{#snippet flowSwitch(text: string, toPaste: boolean)}
	<Button
		variant="link"
		class="h-auto max-w-full p-0 whitespace-normal"
		disabled={toPaste ? continuing : submitting}
		onclick={() => (pasting = toPaste)}
	>
		{text}
	</Button>
{/snippet}

{#if googleHandoffState.phase === "signingIn"}
	<Card.Root class="m-auto w-full max-w-sm gap-2">
		<Card.Header>
			<Card.Title role="heading" aria-level={1}>
				{t("auth.signIn.google.signingIn.title")}
			</Card.Title>
			<Card.Description>
				{t("auth.signIn.google.signingIn.description")}
			</Card.Description>
		</Card.Header>
		<Card.Content class="flex justify-center py-4">
			<Spinner class="size-6" />
		</Card.Content>
	</Card.Root>
{:else}
	<div class="m-auto flex w-full max-w-sm flex-col gap-3">
		<form
			onsubmit={async (event) => {
				event.preventDefault();
				try {
					submitting = true;
					finishSignIn(
						await callMethod("sign_in_with_google_token", {
							token: token.trim(),
						}),
					);
				} catch (error) {
					reportSignInFailure({ error });
				} finally {
					submitting = false;
				}
			}}
			class="contents"
		>
			<Card.Root class="gap-4">
				<Card.Header>
					<Card.Title role="heading" aria-level={1}>
						{t("auth.signIn.google.title")}
					</Card.Title>
					<Card.Description>
						{#if view === "install" && isPlayBuild()}
							<Rich
								key="auth.signIn.google.install.playDescription"
								{companionLink}
							/>
						{:else if view === "install"}
							<Rich
								key="auth.signIn.google.install.description"
								{companionLink}
							/>
							{#if installedFromFdroid()}
								<span class="mt-2 block">
									{t("common.addons.fdroidNotice")}
								</span>
							{/if}
						{:else if view === "continue" && mode === "window"}
							{t("auth.signIn.google.window.description")}
						{:else if view === "continue"}
							<Rich
								key="auth.signIn.google.continue.description"
								{companionLink}
							/>
						{:else if mode === "window"}
							<ol class="ms-5 list-decimal">
								<li>
									<Rich
										key="auth.signIn.google.paste.browserSteps.install"
										{extensionLink}
									/>
								</li>
								<li>
									{t(
										"auth.signIn.google.paste.browserSteps.copyToken",
									)}
								</li>
								<li>
									{t(
										"auth.signIn.google.paste.browserSteps.submit",
										{ button: t("auth.signIn.submit") },
									)}
								</li>
							</ol>
						{:else}
							<ol class="ms-5 list-decimal">
								<li>
									<Rich
										key="auth.signIn.google.paste.steps.install"
										{companionLink}
									/>
								</li>
								<li>
									{t(
										"auth.signIn.google.paste.steps.copyToken",
									)}
								</li>
								<li>
									{t(
										"auth.signIn.google.paste.steps.submit",
										{ button: t("auth.signIn.submit") },
									)}
								</li>
							</ol>
						{/if}
					</Card.Description>
				</Card.Header>
				{#if view === "paste"}
					<Card.Content>
						<div class="mt-2 grid gap-2">
							<Label for="token">
								{t("auth.signIn.google.paste.token.label")}
							</Label>
							<Textarea
								id="token"
								placeholder={t(
									"auth.signIn.google.paste.token.placeholder",
								)}
								required
								rows={5}
								bind:value={token}
								disabled={submitting}
								class="rounded-lg font-mono text-sm"
							/>
						</div>
					</Card.Content>
				{/if}
				<Card.Footer class="flex-col gap-2">
					{#if view === "install"}
						<Button
							class="w-full"
							disabled={install.busy}
							aria-busy={install.busy}
							onclick={installCompanion}
						>
							{#if install.busy}
								<Spinner aria-hidden="true" />
							{/if}
							{install.label}
						</Button>
					{:else if view === "continue"}
						<Button
							class="w-full"
							disabled={continuing}
							aria-busy={continuing}
							onclick={continueSignIn}
						>
							{#if continuing}
								<Spinner aria-hidden="true" />
							{/if}
							{t("common.actions.continue")}
						</Button>
					{:else}
						<Button
							type="submit"
							class="w-full"
							disabled={submitting || token.trim().length === 0}
							aria-busy={submitting}
						>
							{#if submitting}
								<Spinner aria-hidden="true" />
							{/if}
							{t("auth.signIn.submit")}
						</Button>
					{/if}
					<Button
						variant="outline"
						class="w-full"
						href="/auth/sign-in"
						disabled={submitting || continuing}
					>
						{t("auth.signIn.google.goBack")}
					</Button>
				</Card.Footer>
			</Card.Root>
		</form>
		{#if mode !== "paste"}
			<p class="text-center text-sm text-muted-foreground">
				{#if view !== "paste"}
					<Rich key="auth.signIn.google.pasteManually">
						{#snippet pasteButton(text)}
							{@render flowSwitch(text, true)}
						{/snippet}
					</Rich>
				{:else if mode === "window"}
					<Rich key="auth.signIn.google.useWindow">
						{#snippet windowButton(text)}
							{@render flowSwitch(text, false)}
						{/snippet}
					</Rich>
				{:else}
					<Rich key="auth.signIn.google.useCompanion">
						{#snippet companionButton(text)}
							{@render flowSwitch(text, false)}
						{/snippet}
					</Rich>
				{/if}
			</p>
		{/if}
	</div>
{/if}
