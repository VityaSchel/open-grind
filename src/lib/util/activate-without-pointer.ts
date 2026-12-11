const ACTIVATION_KEYS = new Set(["Enter", " "]);
const CONTROL = 'button, a[href], [role="button"]';

function cameFromInnerControl({ target, currentTarget }: Event): boolean {
	return (
		target instanceof Element && target.closest(CONTROL) !== currentTarget
	);
}

export function activatesWithoutPointer(activate: () => void) {
	return {
		onkeydown: (event: KeyboardEvent) => {
			if (!ACTIVATION_KEYS.has(event.key) || cameFromInnerControl(event))
				return;
			event.preventDefault();
			if (!event.repeat) activate();
		},
		// A screen reader's activation is a click with no pointer behind it.
		onclick: (event: MouseEvent) => {
			if (event.detail === 0 && !cameFromInnerControl(event)) activate();
		},
	};
}
