import type { Profile } from "#lib/model/users/profiles.ts";

export type ProfileLoad = { profileId: number; profile: Profile };

export type ProfileLoadListener = (load: ProfileLoad) => void;

const profileLoadListeners = new Set<ProfileLoadListener>();

export function onProfileLoad(listener: ProfileLoadListener): () => void {
	profileLoadListeners.add(listener);
	return () => {
		profileLoadListeners.delete(listener);
	};
}

export function announceProfileLoad(load: ProfileLoad): void {
	for (const listener of profileLoadListeners) listener(load);
}
