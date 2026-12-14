// Takes only the unseen messages on the newer side of the newest seen one:
// pagination appends older history that was never on screen, and history must
// not read as new.
export function newerThanSeen<Message extends { messageId: string }>({
	messages,
	seenMessageIds,
}: {
	messages: Message[];
	seenMessageIds: ReadonlySet<string>;
}): Message[] {
	const boundary = messages.findIndex(({ messageId }) =>
		seenMessageIds.has(messageId),
	);
	return boundary === -1 ? [] : messages.slice(0, boundary);
}
