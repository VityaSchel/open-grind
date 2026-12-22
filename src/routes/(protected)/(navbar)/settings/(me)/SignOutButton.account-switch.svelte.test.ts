import { decode, encode } from "@msgpack/msgpack";
import {
	afterEach,
	beforeAll,
	beforeEach,
	describe,
	expect,
	it,
	vi,
} from "vitest";

import { conversation, settled } from "#lib/chat/conversations-test-helpers.ts";
import { defaultFilters } from "#lib/model/browse/grid/filters.ts";
import { apiResponseMessageSchema } from "#lib/model/messaging/messages.ts";
import { defaultRightNowFeedFilters } from "#lib/model/right-now/filters.ts";
import { runningOn } from "#lib/test/platform.ts";

const { native, goto, page, files, push, toast, listeners, answers } =
	vi.hoisted(() => ({
		native: vi.fn(),
		goto: vi.fn(),
		page: {
			route: { id: "/(protected)/chat" },
			url: new URL("http://localhost/"),
		},
		files: new Map<string, number[]>(),
		listeners: new Map<string, (event: { payload: unknown }) => void>(),
		answers: new Map<number, () => void>(),
		push: {
			pushAvailableHere: () => true,
			fastModeOptions: () => ["addon", "relay"],
			fcmServiceInstalled: () => Promise.resolve(true),
			setNotificationsEnabled: vi.fn(async () => {}),
			deletePushToken: vi.fn(async () => {}),
			forgetRelay: vi.fn(async () => {}),
			dropRelayOrphans: vi.fn(async () => {}),
			shownPushConversations: vi.fn(() => Promise.resolve([])),
		},
		toast: {
			custom: vi.fn(),
			error: vi.fn(),
			warning: vi.fn(),
			success: vi.fn(),
			dismiss: vi.fn(),
		},
	}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: native }));
vi.mock("@tauri-apps/api/event", () => ({
	listen: (event: string, handler: (event: { payload: unknown }) => void) => {
		listeners.set(event, handler);
		return Promise.resolve(() => listeners.delete(event));
	},
}));
vi.mock("$app/navigation", () => ({ goto }));
vi.mock("$app/state", () => ({ page }));
vi.mock("#lib/push/index.ts", () => push);
vi.mock("svelte-sonner", () => ({ toast }));

const FIRST = 101;
const SECOND = 202;
const PEER = 7;
const refuseWithoutCaptcha = vi
	.fn()
	.mockRejectedValue({
		kind: "Api",
		message: { code: 18, message: "Captcha required" },
	});
let profileId: number | null;
let hidden: boolean;
let captchaRequired: boolean;
let requests: number;
let testing: typeof import("@testing-library/svelte");

async function askFrontend(phase: "release" | "clear"): Promise<void> {
	const listener = listeners.get("auth:release-hidden-account");
	if (!listener) throw new Error("Nothing watches for hidden accounts");
	requests += 1;
	const id = requests;
	const answered = new Promise<void>((resolve) => answers.set(id, resolve));
	listener({ payload: { id, phase, remainingMs: 20_000 } });
	await answered;
}

async function signInOverAnySession(args?: Record<string, unknown>) {
	if (profileId !== null) {
		await askFrontend("release");
		profileId = null;
		await askFrontend("clear");
	}
	if (captchaRequired && args?.captchaToken === undefined)
		return refuseWithoutCaptcha();
	profileId = SECOND;
	hidden = false;
	return { profileId, restriction: null };
}

function response(body: unknown): string {
	return btoa(
		String.fromCharCode(
			...encode({
				status: 200,
				body: new TextEncoder().encode(JSON.stringify(body)),
			}),
		),
	);
}

beforeAll(async () => {
	await Promise.all([
		import("@testing-library/svelte"),
		import("#lib/chat/conversations-context.svelte.ts"),
		import("./SignOutButton.svelte"),
		import("../../../../auth/sign-in/SignInForm.svelte"),
		import("../../../../auth/sign-in/google/GoogleSignInForm.svelte"),
		import("#lib/components/feedback/GoogleHandoffConfirmAlert.svelte"),
	]);
}, 30_000);

beforeEach(async () => {
	runningOn("android");
	vi.resetModules();
	vi.clearAllMocks();
	files.clear();
	listeners.clear();
	answers.clear();
	localStorage.clear();
	profileId = FIRST;
	hidden = false;
	captchaRequired = false;
	requests = 0;
	page.route.id = "/(protected)/chat";
	page.url = new URL("http://localhost/");
	goto.mockImplementation((path: string) => {
		page.route.id = path.startsWith("/auth/") ? path : "/(protected)/chat";
		return Promise.resolve();
	});
	native.mockImplementation(
		(command: string, args?: Record<string, unknown>) =>
			Promise.resolve().then((): unknown => {
				switch (command) {
					case "current_session":
						return {
							profileId: hidden ? null : profileId,
							expiresAt: 60_000,
							stale: false,
						};
					case "read_app_data":
						return files.get(String(args?.file)) ?? null;
					case "write_app_data":
						files.set(
							String(args?.file),
							Array.from(atob(String(args?.content)), (c) =>
								c.charCodeAt(0),
							),
						);
						return null;
					case "remove_app_data":
						files.delete(String(args?.file));
						return null;
					case "storage_backend":
						return "keyring";
					case "session_feature_flags":
						return [];
					case "google_handoff_pending":
					case "backend_ready":
						return true;
					case "discard_google_handoff":
						return null;
					case "sign_out":
						profileId = null;
						return true;
					case "hidden_account_released":
						answers.get(Number(args?.id))?.();
						return null;
					case "mint_recaptcha_token":
						return "captcha-token";
					case "sign_in_with_email":
					case "sign_in_with_google":
					case "sign_in_with_google_token":
					case "sign_in_with_facebook":
					case "sign_in_with_google_handoff":
						return signInOverAnySession(args);
					case "request": {
						const { path } = decode(
							Uint8Array.from(atob(String(args?.payload)), (c) =>
								c.charCodeAt(0),
							),
						) as { path: string };
						if (path.startsWith("/v1/favorites/notes/")) {
							return response({
								notes: `private note ${profileId}`,
								phoneNumber: "",
							});
						}
						if (path.startsWith("/v4/inbox?")) {
							return response({
								entries: [
									conversation(`private:${profileId}`, 1000, {
										unreadCount: 1,
										rightNow: "NOT_ACTIVE",
									}),
								],
								nextPage: null,
							});
						}
						throw new Error(`Unexpected request ${path}`);
					}
					default:
						throw new Error(`Unexpected command ${command}`);
				}
			}),
	);
	testing = await import("@testing-library/svelte");
});

afterEach(() => testing.cleanup());

async function firstAccount() {
	const preferences = await import("#lib/app-data/preferences.svelte.ts");
	const favorites = await import("#lib/api/users/favorites.ts");
	const conversations =
		await import("#lib/chat/conversations-context.svelte.ts");
	const markers = await import("#lib/chat/inbox-last-viewed.svelte.ts");
	const taps = await import("#lib/interest/taps-last-viewed.ts");
	const incoming =
		await import("#lib/components/incoming-message-toast/incoming-message-toast-manager.ts");
	const { load } = await import("../../../+layout");
	const loadEvent = {} as Parameters<typeof load>[0];
	expect(await load(loadEvent)).toEqual({ ourProfileId: FIRST });
	await preferences.setPreferences({
		units: "imperial",
		geohash: "u33dc0cpgp00",
		notificationsEnabled: true,
		autoUpdateLocation: true,
		gridSearchFilters: { ...defaultFilters, isFavorite: true },
		rightNowFeedFilters: {
			...defaultRightNowFeedFilters,
			hostingEnabled: true,
		},
	});
	markers.inboxLastViewed.save({ profileId: FIRST, at: 1000 });
	taps.tapsLastViewed.save({ profileId: FIRST, at: 2000 });
	const state = conversations.getOrCreateConversationsState(FIRST);
	await settled(state);
	expect(state.entries.map(({ data }) => data.conversationId)).toEqual([
		`private:${FIRST}`,
	]);
	state.drafts.save({
		conversationId: "shared-chat",
		text: "private first-account draft",
	});
	state.drafts.setReplyTo({
		conversationId: "shared-chat",
		messageId: "first-account-message",
	});
	expect(await favorites.getFavoriteNote({ profileId: PEER })).toMatchObject({
		notes: `private note ${FIRST}`,
	});
	incoming.showIncomingMessageToast({
		conversationId: `private:${FIRST}`,
		message: apiResponseMessageSchema.parse({
			messageId: "first-account-message",
			conversationId: `private:${FIRST}`,
			senderId: PEER,
			timestamp: 1000,
			type: "Text",
			body: { text: "private first-account message" },
		}),
	});
	return { preferences, favorites, conversations, markers, taps, state };
}

async function assertSecondAccount(
	app: Awaited<ReturnType<typeof firstAccount>>,
) {
	const { signedInProfileId } = await import("#lib/api/current-session.ts");
	expect(await signedInProfileId()).toBe(SECOND);
	const { load } = await import("../../../+layout");
	const loadEvent = {} as Parameters<typeof load>[0];
	expect(await load(loadEvent)).toEqual({ ourProfileId: SECOND });
	expect(app.preferences.preferencesSnapshot()).toMatchObject({
		units: "imperial",
		geohash: null,
		notificationsEnabled: false,
		autoUpdateLocation: false,
	});
	expect(app.markers.inboxLastViewed.load(FIRST)).toBe(0);
	expect(app.taps.tapsLastViewed.load(FIRST)).toBe(0);
	expect(
		app.preferences.preferencesSnapshot().gridSearchFilters,
	).toBeUndefined();
	expect(
		app.preferences.preferencesSnapshot().rightNowFeedFilters,
	).toBeUndefined();
	expect(app.state.drafts.get("shared-chat")).toBe("");
	expect(app.state.drafts.replyTo("shared-chat")).toBeNull();
	expect(toast.dismiss).toHaveBeenCalledWith(`private:${FIRST}`);
	expect(push.setNotificationsEnabled).toHaveBeenCalledWith(false);
	expect(push.deletePushToken).toHaveBeenCalledOnce();
	expect(
		await app.favorites.getFavoriteNote({ profileId: PEER }),
	).toMatchObject({ notes: `private note ${SECOND}` });
	const next = app.conversations.getOrCreateConversationsState(SECOND);
	expect(next).not.toBe(app.state);
	await settled(next);
	expect(next.ourProfileId).toBe(SECOND);
	expect(next.entries.map(({ data }) => data.conversationId)).toEqual([
		`private:${SECOND}`,
	]);
	expect(next.drafts.get("shared-chat")).toBe("");
	expect(next.drafts.replyTo("shared-chat")).toBeNull();
	app.state.drafts.save({
		conversationId: "shared-chat",
		text: "late first-account draft",
	});
	expect(app.state.drafts.get("shared-chat")).toBe("");
	expect(next.drafts.get("shared-chat")).toBe("");
	const stored = files.get("preferences");
	expect(stored).toBeDefined();
	await next.destroy();
	vi.resetModules();
	const restarted = await import("#lib/app-data/preferences.svelte.ts");
	await restarted.hydratePreferences();
	expect(restarted.preferencesSnapshot()).toMatchObject({
		units: "imperial",
		geohash: null,
		notificationsEnabled: false,
		autoUpdateLocation: false,
	});
	expect(restarted.preferencesSnapshot().gridSearchFilters).toBeUndefined();
	expect(restarted.preferencesSnapshot().rightNowFeedFilters).toBeUndefined();
}

describe("account changes through the real auth, cache and preferences flow", () => {
	it("signs out through the confirmation and signs in as a different account without leaking private state", async () => {
		const { render, fireEvent, screen, cleanup } = testing;
		const app = await firstAccount();
		const { default: SignOutButton } =
			await import("./SignOutButton.svelte");
		render(SignOutButton);
		await fireEvent.click(screen.getByRole("button", { name: "Sign out" }));
		await fireEvent.click(
			await screen.findByRole("button", { name: "Continue" }),
		);
		await vi.waitFor(() =>
			expect(screen.queryByRole("alertdialog")).toBeNull(),
		);
		await vi.waitFor(() =>
			expect(app.preferences.preferencesSnapshot()).toMatchObject({
				notificationsEnabled: false,
				geohash: null,
			}),
		);
		expect(profileId).toBeNull();
		expect(goto).toHaveBeenCalledWith("/auth/sign-in");
		cleanup();
		const { default: SignInForm } =
			await import("../../../../auth/sign-in/SignInForm.svelte");
		render(SignInForm);
		await fireEvent.input(screen.getByLabelText("Email"), {
			target: { value: "second@example.com" },
		});
		await fireEvent.input(screen.getByLabelText("Password"), {
			target: { value: "second-password" },
		});
		await fireEvent.click(screen.getByRole("button", { name: "Sign in" }));
		await vi.waitFor(() => expect(goto).toHaveBeenLastCalledWith("/"));
		await assertSecondAccount(app);
	});

	it("confirms a Google account switch and signs in without leaking private state", async () => {
		const { render, fireEvent, screen } = testing;
		const app = await firstAccount();
		const { consumeGoogleHandoff } =
			await import("#lib/api/google-handoff.ts");
		const { default: Confirm } =
			await import("#lib/components/feedback/GoogleHandoffConfirmAlert.svelte");
		render(Confirm);
		const switching = consumeGoogleHandoff();
		await fireEvent.click(
			await screen.findByRole("button", { name: "Continue" }),
		);
		await switching;
		expect(native).toHaveBeenCalledWith("sign_out", undefined);
		expect(native).toHaveBeenCalledWith("sign_in_with_google_handoff");
		expect(native).not.toHaveBeenCalledWith("discard_google_handoff");
		expect(goto).toHaveBeenCalledWith("/auth/sign-in/google");
		expect(goto).toHaveBeenLastCalledWith("/");
		await vi.waitFor(() =>
			expect(screen.queryByRole("alertdialog")).toBeNull(),
		);
		expect(toast.error).not.toHaveBeenCalled();
		await assertSecondAccount(app);
	});
});

describe("a sign-in over a session the app could not see", () => {
	async function hiddenFirstAccount() {
		const app = await firstAccount();
		hidden = true;
		const signOut = await import("#lib/api/sign-out.ts");
		await signOut.startHiddenAccountWatch();
		const seen: [string, number | null][] = [];
		signOut.onSignOut(() => {
			seen.push(["release", profileId]);
			return Promise.resolve();
		});
		push.deletePushToken.mockImplementationOnce(() => {
			seen.push(["clear", profileId]);
			return Promise.resolve();
		});
		return { app, seen, onSignOut: signOut.onSignOut };
	}

	async function signedInWithoutLeaking({
		app,
		seen,
	}: Awaited<ReturnType<typeof hiddenFirstAccount>>) {
		await vi.waitFor(() => expect(goto).toHaveBeenLastCalledWith("/"));
		expect(seen).toEqual([
			["release", FIRST],
			["clear", null],
		]);
		expect(native).not.toHaveBeenCalledWith("sign_out", expect.anything());
		expect(toast.error).not.toHaveBeenCalled();
		await assertSecondAccount(app);
	}

	async function renderSignInForm() {
		const { default: SignInForm } =
			await import("../../../../auth/sign-in/SignInForm.svelte");
		testing.render(SignInForm);
	}

	async function signInByEmail() {
		const { fireEvent, screen } = testing;
		await renderSignInForm();
		await fireEvent.input(screen.getByLabelText("Email"), {
			target: { value: "second@example.com" },
		});
		await fireEvent.input(screen.getByLabelText("Password"), {
			target: { value: "second-password" },
		});
		await fireEvent.click(screen.getByRole("button", { name: "Sign in" }));
	}

	it("signs in by email after releasing and clearing the hidden account", async () => {
		const signedIn = await hiddenFirstAccount();

		await signInByEmail();

		await signedInWithoutLeaking(signedIn);
	});

	it("keeps the form busy while the hidden account is released", async () => {
		const signedIn = await hiddenFirstAccount();
		const releasing = Promise.withResolvers<void>();
		signedIn.onSignOut(() => releasing.promise);

		await signInByEmail();
		const button = testing.screen.getByRole("button", { name: "Sign in" });
		await vi.waitFor(() =>
			expect(button.getAttribute("aria-busy")).toBe("true"),
		);
		expect(button).toHaveProperty("disabled", true);
		expect(goto).not.toHaveBeenCalledWith("/");
		releasing.resolve();

		await signedInWithoutLeaking(signedIn);
	});

	it("releases the hidden account before the email sign-in asks for a captcha", async () => {
		captchaRequired = true;
		const signedIn = await hiddenFirstAccount();

		await signInByEmail();

		await signedInWithoutLeaking(signedIn);
		expect(native).toHaveBeenCalledWith(
			"sign_in_with_email",
			expect.objectContaining({ captchaToken: "captcha-token" }),
		);
	});

	it("signs in with Google after releasing and clearing the hidden account", async () => {
		const signedIn = await hiddenFirstAccount();
		await renderSignInForm();

		await testing.fireEvent.click(
			testing.screen.getByRole("button", { name: "Sign in with Google" }),
		);

		await signedInWithoutLeaking(signedIn);
	});

	it("signs in with Facebook even when releasing the hidden account fails", async () => {
		const signedIn = await hiddenFirstAccount();
		signedIn.onSignOut(() => Promise.reject(new Error("offline")));
		await renderSignInForm();

		await testing.fireEvent.click(
			testing.screen.getByRole("button", {
				name: "Sign in with Facebook",
			}),
		);

		await signedInWithoutLeaking(signedIn);
	});

	it("signs in with a pasted Google token after releasing and clearing the hidden account", async () => {
		const signedIn = await hiddenFirstAccount();
		runningOn("linux");
		const { fireEvent, screen } = testing;
		const { default: GoogleSignInForm } =
			await import("../../../../auth/sign-in/google/GoogleSignInForm.svelte");
		testing.render(GoogleSignInForm);

		await fireEvent.click(
			await screen.findByRole("button", {
				name: "paste the OAuth token manually",
			}),
		);
		await fireEvent.input(await screen.findByLabelText("Token"), {
			target: { value: "google-token" },
		});
		await fireEvent.click(screen.getByRole("button", { name: "Sign in" }));

		await signedInWithoutLeaking(signedIn);
		expect(native).toHaveBeenCalledWith("sign_in_with_google_token", {
			token: "google-token",
		});
	});

	it("takes a Google handoff without asking to switch accounts the app could not see", async () => {
		const signedIn = await hiddenFirstAccount();
		const { consumeGoogleHandoff } =
			await import("#lib/api/google-handoff.ts");

		await consumeGoogleHandoff();

		expect(goto).toHaveBeenCalledWith("/auth/sign-in/google");
		expect(native).toHaveBeenCalledWith("sign_in_with_google_handoff");
		await signedInWithoutLeaking(signedIn);
	});
});
