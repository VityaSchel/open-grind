// WebKit never frees an animation that script created. Left attached, its
// handler holds a component and its effect holds the animated element with
// everything inside it.
export function endAnimation(animation: Animation): void {
	animation.onfinish = null;
	animation.cancel();
	animation.effect = null;
}
