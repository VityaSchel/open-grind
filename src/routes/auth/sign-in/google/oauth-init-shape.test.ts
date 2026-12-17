import { readFileSync } from "node:fs";
import { afterEach, describe, expect, it, vi } from "vitest";

const INIT = "src-tauri/src/api/google_oauth/oauth_init.js";
const RELAY =
	"src-tauri/vendor/grindr-google-oauth-webextension/shared/google-relay.js";
const RESULT_URL = "https://web.grindr.com/__open_grind_oauth__";

const read = (path: string) => readFileSync(path, "utf8");

// eslint-disable-next-line @typescript-eslint/no-implied-eval
const compile = (source: string) => new Function(source);

const buildScript = (config: unknown) =>
	`${read(RELAY)}\n(${read(INIT)})(${JSON.stringify(config)});`;

const runOn = (origin: string) => {
	const replace = vi.fn<(url: string) => void>();
	// eslint-disable-next-line @typescript-eslint/no-implied-eval
	new Function("location", buildScript({ nonce: "abc123" }))({
		origin,
		replace,
	});
	return replace;
};

type Opener = { postMessage: (data: unknown, origin: string) => void };

const originalOpener = Object.getOwnPropertyDescriptor(window, "opener");

afterEach(() => {
	if (originalOpener) Object.defineProperty(window, "opener", originalOpener);
	else Reflect.deleteProperty(window, "opener");
	Reflect.deleteProperty(window, "__grindrGoogleRelay");
});

describe("google oauth init script", () => {
	it("parses as JavaScript once assembled the way web.rs assembles it", () => {
		expect(() => compile(buildScript({ nonce: "abc123" }))).not.toThrow();
	});

	it("is a function expression taking the config argument", () => {
		const init: unknown = compile(`return (${read(INIT)});`)();
		expect(typeof init).toBe("function");
		expect((init as (config: unknown) => void).length).toBe(1);
	});

	it("leaves pages other than Google's alone and removes the relay global", () => {
		const addEventListener = vi.spyOn(window, "addEventListener");
		runOn("https://web.grindr.com");
		expect(addEventListener).not.toHaveBeenCalledWith(
			"message",
			expect.anything(),
			true,
		);
		expect("__grindrGoogleRelay" in window).toBe(false);
		addEventListener.mockRestore();
	});

	it("hands Google's token to Rust on the result URL with the nonce", () => {
		const replace = runOn("https://accounts.google.com");
		(window.opener as Opener).postMessage(
			{ authResult: { access_token: "ya29.a/b" } },
			"https://web.grindr.com",
		);
		expect(replace).toHaveBeenCalledExactlyOnceWith(
			`${RESULT_URL}?nonce=abc123&token=ya29.a%2Fb`,
		);
	});

	it("reports a refused sign-in as canceled", () => {
		const replace = runOn("https://accounts.google.com");
		(window.opener as Opener).postMessage(
			{ error: "access_denied" },
			"https://web.grindr.com",
		);
		expect(replace).toHaveBeenCalledExactlyOnceWith(
			`${RESULT_URL}?nonce=abc123&error=Sign-in%20canceled`,
		);
	});

	it("never reads the nonce or stylesheet off window", () => {
		const source = read(INIT);
		expect(source).not.toContain("window.__grindrOauthCss");
		expect(source).toContain("config.nonce");
	});

	it("takes Google's page messages only from Google's origin", () => {
		expect(read(RELAY)).toContain("event.origin === GOOGLE_ORIGIN");
	});

	it("does not patch HTMLFormElement", () => {
		expect(read(INIT)).not.toContain("HTMLFormElement");
	});
});
