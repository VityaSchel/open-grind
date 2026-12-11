export function createDetached<T>(create: () => T): {
	value: T;
	release: () => void;
} {
	let value!: T;
	const release = $effect.root(() => {
		value = create();
	});
	return { value, release };
}
