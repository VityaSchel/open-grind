export type Checkout = {
	version: string;
	head: string;
	tagged: string | null;
	changes: string;
};

export function uploadBlocker({
	version,
	head,
	tagged,
	changes,
}: Checkout): string | null {
	if (tagged === null) return `there is no tag v${version}`;
	if (tagged !== head)
		return `v${version} is ${tagged.slice(0, 9)} and ${head.slice(0, 9)} is checked out`;
	if (changes !== "") return `the checkout has changes:\n${changes}`;
	return null;
}
