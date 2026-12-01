export function formatStopwatch(elapsedMs: number): string {
	const totalTenths = Math.floor(Math.max(elapsedMs, 0) / 100);
	const totalSeconds = Math.floor(totalTenths / 10);
	const minutes = Math.floor(totalSeconds / 60);
	const paddedSeconds = String(totalSeconds % 60).padStart(2, "0");
	return `${minutes}:${paddedSeconds},${totalTenths % 10}`;
}
