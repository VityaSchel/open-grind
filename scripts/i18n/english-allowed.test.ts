import { describe, expect, it } from "vitest";

import { readEnglishAllowed } from "./english-allowed";

const messages = new Set(["shell.rightNow", "chat.gaymoji"]);

const read = (text: string) => readEnglishAllowed({ text, messages });

describe("readEnglishAllowed", () => {
	it("reads the listed messages", () => {
		expect(read('["chat.gaymoji", "shell.rightNow"]')).toEqual({
			keys: new Set(["chat.gaymoji", "shell.rightNow"]),
			errors: [],
		});
	});

	it("names a listed message that English no longer has", () => {
		expect(read('["chat.gaymoji", "chat.removed"]').errors).toEqual([
			"english-allowed.json: chat.removed: English has no such message",
		]);
	});

	it.each(["[", '"chat.gaymoji"', "[1]"])("rejects %s", (text) => {
		expect(read(text)).toEqual({
			keys: new Set(),
			errors: [
				"english-allowed.json: must hold an array of message keys",
			],
		});
	});
});
