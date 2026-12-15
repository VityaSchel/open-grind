import { cachedFetchPerLanguage } from "#lib/api/cache.ts";
import { fetchRest } from "#lib/api/transport.ts";
import { profileTagsResponseSchema } from "#lib/model/users/tags.ts";

export const getTags = cachedFetchPerLanguage(() =>
	fetchRest("/v1/tags").then((res) =>
		res.jsonParsed(profileTagsResponseSchema),
	),
);
