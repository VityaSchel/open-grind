import { readFileSync } from "node:fs";
import { describe, expect, it, vi } from "vitest";

const INIT = "src-tauri/src/api/google_oauth/oauth_init.js";

const read = (path: string) => readFileSync(path, "utf8");

// eslint-disable-next-line @typescript-eslint/no-implied-eval
const compile = (source: string) => new Function(source);

const buildScript = (config: unknown) =>
	`(${read(INIT)})(${JSON.stringify(config)});`;

describe("google oauth init script", () => {
	it("parses as JavaScript once assembled the way web.rs assembles it", () => {
		expect(() => compile(buildScript({ nonce: "abc123" }))).not.toThrow();
	});

	it("is a function expression taking the config argument", () => {
		const init: unknown = compile(`return (${read(INIT)});`)();
		expect(typeof init).toBe("function");
		expect((init as (config: unknown) => void).length).toBe(1);
	});

	it("leaves pages other than Google's alone", () => {
		const addEventListener = vi.spyOn(window, "addEventListener");
		// eslint-disable-next-line @typescript-eslint/no-implied-eval
		new Function("location", buildScript({ nonce: "abc123" }))({
			origin: "https://web.grindr.com",
		});
		expect(addEventListener).not.toHaveBeenCalledWith(
			"message",
			expect.anything(),
			true,
		);
		addEventListener.mockRestore();
	});

	it("never reads the nonce or stylesheet off window", () => {
		const source = read(INIT);
		expect(source).not.toContain("window.__grindrOauthCss");
		expect(source).toContain("config.nonce");
	});

	it("origin-checks the postMessage listener", () => {
		expect(read(INIT)).toContain("event.origin !== GOOGLE_ORIGIN");
	});

	it("does not patch HTMLFormElement", () => {
		expect(read(INIT)).not.toContain("HTMLFormElement");
	});
});
