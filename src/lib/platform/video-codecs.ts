const H264_BASELINE = 'video/mp4; codecs="avc1.42E01E"';
const AAC = "audio/aac";

export function canDecodeH264(): boolean {
	return document.createElement("video").canPlayType(H264_BASELINE) !== "";
}

export function canDecodeAac(): boolean {
	return document.createElement("audio").canPlayType(AAC) !== "";
}
