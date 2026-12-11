const FILE = "english-allowed.json";

export type EnglishAllowed = {
	readonly keys: ReadonlySet<string>;
	readonly errors: readonly string[];
};

function parseKeys(text: string): readonly string[] | null {
	try {
		const json: unknown = JSON.parse(text);
		return Array.isArray(json) &&
			json.every((key): key is string => typeof key === "string")
			? json
			: null;
	} catch {
		return null;
	}
}

export function readEnglishAllowed({
	text,
	messages,
}: {
	text: string;
	messages: ReadonlySet<string>;
}): EnglishAllowed {
	const keys = parseKeys(text);
	if (keys === null) {
		return {
			keys: new Set(),
			errors: [`${FILE}: must hold an array of message keys`],
		};
	}
	return {
		keys: new Set(keys),
		errors: keys
			.filter((key) => !messages.has(key))
			.map((key) => `${FILE}: ${key}: English has no such message`),
	};
}
