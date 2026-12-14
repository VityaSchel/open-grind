export type StoreLocale = { store: string; app: string };

export const STORE_LOCALES: StoreLocale[] = [
	{ store: "en-US", app: "en" },
	{ store: "fr-FR", app: "fr" },
	{ store: "ru-RU", app: "ru" },
];

export type MessageKey = `${string}:${string}`;
export type Message = (key: MessageKey) => string;

const LOCALES_DIR = Bun.fileURLToPath(
	new URL("../../src/lib/i18n/locales/", import.meta.url),
);

function lookup(catalog: unknown, path: string[]): unknown {
	return path.reduce<unknown>(
		(node, part) =>
			node && typeof node === "object"
				? (node as Record<string, unknown>)[part]
				: undefined,
		catalog,
	);
}

export async function messagesFor(app: string): Promise<Message> {
	const catalogs = new Map<string, unknown>();
	for await (const file of new Bun.Glob("*.json").scan(
		`${LOCALES_DIR}${app}/`,
	)) {
		catalogs.set(
			file.replace(/\.json$/, ""),
			await Bun.file(`${LOCALES_DIR}${app}/${file}`).json(),
		);
	}
	return (key) => {
		const [namespace = "", path = ""] = key.split(":");
		const message = lookup(catalogs.get(namespace), path.split("."));
		if (typeof message !== "string") {
			throw new Error(`No ${app} message for ${key}`);
		}
		return message;
	};
}
