import { cachedFetchPerLanguage } from "#lib/api/cache.ts";
import { fetchRest } from "#lib/api/transport.ts";
import { pronounsSchema } from "#lib/model/users/pronouns.ts";

export const getPronouns = cachedFetchPerLanguage(() =>
	fetchRest("/v1/pronouns").then((res) => res.jsonParsed(pronounsSchema)),
);
