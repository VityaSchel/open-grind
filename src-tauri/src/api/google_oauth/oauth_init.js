(config) => {
	"use strict";

	const GOOGLE_ORIGIN = "https://accounts.google.com";
	const RESULT_URL = "https://web.grindr.com/__open_grind_oauth__";
	const CANCELED = "Sign-in canceled";

	const reportToRust = (query) => {
		try {
			location.replace(
				`${RESULT_URL}?nonce=${encodeURIComponent(config.nonce)}&${query}`,
			);
		} catch {}
	};
	const reportToken = (token) =>
		reportToRust(`token=${encodeURIComponent(token)}`);
	const reportError = (message) =>
		reportToRust(`error=${encodeURIComponent(String(message))}`);

	const maskRequestedWithHeader = () => {
		const HEADER = "X-Requested-With";
		try {
			const open = XMLHttpRequest.prototype.open;
			XMLHttpRequest.prototype.open = function (...args) {
				const result = open.apply(this, args);
				try {
					this.setRequestHeader(HEADER, "");
				} catch {}
				return result;
			};
		} catch {}
		try {
			const nativeFetch = window.fetch;
			if (nativeFetch) {
				window.fetch = function (input, init) {
					try {
						const headers = new Headers();
						if (input && typeof input === "object" && input.headers) {
							input.headers.forEach((value, key) => headers.set(key, value));
						}
						if (init?.headers) {
							new Headers(init.headers).forEach((value, key) =>
								headers.set(key, value),
							);
						}
						headers.set(HEADER, "");
						init = { ...init, headers };
					} catch {}
					return nativeFetch.call(this, input, init);
				};
			}
		} catch {}
	};

	const relay = window.__grindrGoogleRelay;
	Reflect.deleteProperty(window, "__grindrGoogleRelay");
	maskRequestedWithHeader();
	if (!relay || location.origin !== GOOGLE_ORIGIN) return;
	relay.standIn((result) => {
		if (result.token) reportToken(result.token);
		else reportError(CANCELED);
	});
}
