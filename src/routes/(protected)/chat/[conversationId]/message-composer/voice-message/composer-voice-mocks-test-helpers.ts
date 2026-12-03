import { vi } from "vitest";

import type { Drafts } from "#lib/chat/drafts.svelte.ts";
import type { playHaptic } from "#lib/haptics.ts";
import type {
	answerVoicePing,
	cancelVoice,
	startVoice,
} from "#lib/platform/voice-recorder.ts";
import type { ComposerSheetsState } from "../composer-sheets-state.svelte";

export const conversations: { drafts: Drafts | null } = { drafts: null };
export const composerSheets: { current: ComposerSheetsState | null } = {
	current: null,
};
type Leaving = {
	from: { url: URL };
	to: { url: URL } | null;
	willUnload: boolean;
};
export const navigations: ((leaving: Leaving) => void)[] = [];
export const sonner = { toast: { error: vi.fn() } };

export const voice = {
	startVoice: vi.fn<typeof startVoice>(),
	beginVoice: vi.fn(() => Promise.resolve(true)),
	finishVoice: vi.fn(() => Promise.resolve({ durationMs: 4000 })),
	uploadVoice: vi.fn(() =>
		Promise.resolve({ mediaId: 7, url: "", mediaHash: "" }),
	),
	cancelVoice: vi.fn<typeof cancelVoice>(() => Promise.resolve()),
	answerVoicePing: vi.fn<typeof answerVoicePing>(() =>
		Promise.resolve("recording"),
	),
};

export const navigation = {
	onNavigate: () => {},
	beforeNavigate: (callback: (leaving: Leaving) => void) => {
		navigations.push(callback);
	},
};
export const exclusion = {
	element: null as Element | null,
	excludeFromSystemGestures: (element: Element) => {
		exclusion.element = element;
		return () => {
			exclusion.element = null;
		};
	},
};
export const haptics = { playHaptic: vi.fn<typeof playHaptic>() };
export const conversationsContext = { getConversations: () => conversations };
export const sendMediaOffer = {
	getSendMediaOffer: () => ({ lend: () => {}, offer: async () => {} }),
};
export const conversationState = {
	getConversationState: () => () => ({ conversationId: "a:1" }),
};
export const getComposerSheets = () => composerSheets.current;
