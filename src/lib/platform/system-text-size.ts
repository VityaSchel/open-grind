import { currentPlatform } from "#lib/platform/os.ts";

const DEFAULT_BODY_PX = 17;
const LARGEST_SCALE = 2;

// WKWebView ignores the system's Text Size except in its own text styles, so one
// hidden element in the body style tells how far the setting is from its default.
function followIosTextSize(): () => void {
	const gauge = document.createElement("div");
	gauge.ariaHidden = "true";
	gauge.style.cssText =
		"position: fixed; visibility: hidden; width: 1em; height: 1em; font: -apple-system-body; -webkit-text-size-adjust: 100%";
	const follow = () => {
		const bodyPx = Number.parseFloat(getComputedStyle(gauge).fontSize);
		const scale = Math.min(LARGEST_SCALE, bodyPx / DEFAULT_BODY_PX);
		document.body.style.setProperty(
			"-webkit-text-size-adjust",
			`${scale * 100}%`,
		);
	};
	const observer = new ResizeObserver(follow);
	document.body.append(gauge);
	follow();
	observer.observe(gauge);
	return () => {
		observer.disconnect();
		gauge.remove();
		document.body.style.removeProperty("-webkit-text-size-adjust");
	};
}

export function followSystemTextSize(): () => void {
	switch (currentPlatform()) {
		case "ios":
			return followIosTextSize();
		case "android":
		case "linux":
		case "macos":
		case "windows":
			return () => {};
	}
}
