import { nearestScrollableAncestor } from "#lib/util/scroll.ts";

type ObserveIntersectionOptions = {
	handle?: () => unknown;
	root?: Element | null;
	rootMargin?: string;
	once?: boolean;
};

export function observeIntersection(
	node: HTMLElement,
	{ handle, root, rootMargin, once = false }: ObserveIntersectionOptions,
): { destroy: () => void } {
	if (handle === undefined) return { destroy: () => {} };
	const observer = new IntersectionObserver(
		(entries) => {
			if (!entries.at(-1)?.isIntersecting) return;
			if (once) observer.disconnect();
			void Promise.resolve(handle()).catch((error: unknown) =>
				console.error(error),
			);
		},
		{
			root: root === undefined ? nearestScrollableAncestor(node) : root,
			rootMargin,
		},
	);
	observer.observe(node);
	return {
		destroy: () => {
			observer.disconnect();
		},
	};
}
