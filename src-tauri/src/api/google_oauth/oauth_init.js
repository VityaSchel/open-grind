(config) => {
	"use strict";

	const GOOGLE_ORIGIN = "https://accounts.google.com";
	const RESULT_URL = "https://web.grindr.com/__open_grind_oauth__";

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

	const matchAccessTokenInString = (text) => {
		const match = /access_token["'\s]*[=:]\s*["']?([^"'&\s\\)}\]]+)/i.exec(
			text,
		);
		return match ? decodeURIComponent(match[1]) : null;
	};

	const extractAccessToken = (data) => {
		let found = null;
		const walk = (value, depth) => {
			if (found || value == null || depth > 6) return;
			if (typeof value === "string") {
				if (!value.includes("access_token")) return;
				found = matchAccessTokenInString(value);
				if (found) return;
				try {
					walk(JSON.parse(value), depth + 1);
				} catch {}
				return;
			}
			if (typeof value === "object") {
				if (typeof value.access_token === "string") {
					found = value.access_token;
					return;
				}
				for (const key of Object.keys(value)) {
					walk(value[key], depth + 1);
					if (found) return;
				}
			}
		};

		if (typeof data === "string") {
			const direct = matchAccessTokenInString(data);
			if (direct) return direct;
			try {
				walk(JSON.parse(data), 0);
			} catch {
				walk(data, 0);
			}
		} else {
			walk(data, 0);
		}
		return found;
	};

	const captureTokenFromGoogleRelay = () => {
		let captured = false;
		const handle = (data) => {
			if (captured) return;
			const token = extractAccessToken(data);
			const refused = !token && JSON.stringify(data)?.includes("access_denied");
			if (!token && !refused) return;
			captured = true;
			if (token) reportToken(token);
			else reportError("Sign-in canceled");
		};

		const openerStub = {
			closed: false,
			focus: () => {},
			blur: () => {},
			close() {
				this.closed = true;
			},
			postMessage: (data) => handle(data),
		};

		try {
			window.opener = openerStub;
		} catch {}
		if (window.opener !== openerStub) {
			try {
				Object.defineProperty(window, "opener", {
					configurable: true,
					get: () => openerStub,
					set: () => {},
				});
			} catch {}
		}

		try {
			window.addEventListener(
				"message",
				(event) => {
					if (event.origin !== GOOGLE_ORIGIN) return;
					handle(event.data);
				},
				true,
			);
		} catch {}
	};

	maskRequestedWithHeader();
	if (location.origin === GOOGLE_ORIGIN) captureTokenFromGoogleRelay();
}
