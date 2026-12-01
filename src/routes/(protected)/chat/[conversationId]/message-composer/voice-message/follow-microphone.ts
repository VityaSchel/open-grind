import { autoUpdate } from "@floating-ui/dom";
import type { Attachment } from "svelte/attachments";

import { centerOf } from "./recorder-geometry";

export function followsMicrophone({
	microphone,
	onMove,
}: {
	microphone: () => Element;
	onMove: (center: ReturnType<typeof centerOf>) => void;
}): Attachment<HTMLElement> {
	return (follower) => {
		const followed = microphone();
		return autoUpdate(
			followed,
			follower,
			() => onMove(centerOf(followed)),
			{ animationFrame: true },
		);
	};
}
