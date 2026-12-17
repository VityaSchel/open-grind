import { fileURLToPath } from "node:url";
import { type DefaultTheme, defineConfig } from "vitepress";
import footnote from "markdown-it-footnote";

import { icons } from "./icons";

import { loadContext } from "../scripts/generator/context";
import type { StaticSidebarPages } from "../scripts/generator/sidebar";
import { buildSidebar } from "../scripts/generator/sidebar";

const staticPages: StaticSidebarPages = {
	before: [
		{ text: "Getting started", link: "/grindr-api/getting-started" },
		{ text: "Security headers", link: "/grindr-api/security-headers" },
		{ text: "API Authorization", link: "/grindr-api/api-authorization" },
	],
	after: [
		{ text: "Rate limits", link: "/grindr-api/rate-limits" },
		{
			text: "WebSocket",
			link: "/grindr-api/websocket/",
			collapsed: true,
			items: [
				{ text: "Events", link: "/grindr-api/websocket/events" },
				{
					text: "Notification Event",
					link: "/grindr-api/websocket/notification-event",
				},
				{ text: "Commands", link: "/grindr-api/websocket/commands" },
				{ text: "Roger stream", link: "/grindr-api/websocket/roger" },
			],
		},
		{ text: "Push Notifications", link: "/grindr-api/push-notifications" },
		{ text: "Appendix", link: "/grindr-api/appendix" },
		{ text: "Shared types", link: "/grindr-api/shared-types" },
	],
};

const grindrApiReference = buildSidebar(
	loadContext(fileURLToPath(new URL("../lib/openapi.json", import.meta.url))),
	staticPages,
);

const guidesSidebar: DefaultTheme.SidebarItem[] = [
	{
		text: "Install",
		items: [
			{ text: "Download", link: "/guides/download" },
			{ text: "Video codecs on Linux", link: "/guides/codecs" },
		],
	},
	{
		text: "Sign in",
		items: [
			{
				text: "Sign in with Google",
				link: "/guides/sign-in-with-google",
			},
			{
				text: "Sign in with Facebook",
				link: "/guides/sign-in-with-facebook",
			},
			{ text: "reCAPTCHA helper", link: "/guides/recaptcha-helper" },
		],
	},
	{
		text: "Notifications",
		items: [
			{ text: "Set up notifications", link: "/guides/notifications" },
			{
				text: "Open Grind Notifications for iPhone",
				link: "/guides/open-grind-notifications",
			},
			{
				text: "How push.opengrind.org works",
				link: "/guides/push-service",
			},
			{
				text: "Run your own push server",
				link: "/guides/self-hosted-push",
			},
		],
	},
	{
		text: "Features",
		items: [
			{
				text: "Unlimited profiles",
				link: "/guides/features/unlimited-profiles",
			},
			{ text: "No ads", link: "/guides/features/no-ads" },
			{ text: "Privacy", link: "/guides/features/privacy" },
			{
				text: "Location spoofing",
				link: "/guides/features/location-spoofing-teleport",
			},
			{
				text: "Command Center",
				link: "/guides/features/command-center/",
				collapsed: true,
				items: [
					{
						text: "Open profile by ID",
						link: "/guides/features/command-center/open-profile-by-id/",
					},
					{
						text: "Quick filters preset",
						link: "/guides/features/command-center/quick-filters-preset/",
					},
					{
						text: "Quick go to",
						link: "/guides/features/command-center/quick-go-to/",
					},
					{
						text: "Quick warp",
						link: "/guides/features/command-center/quick-warp/",
					},
				],
			},
			{
				text: "Account creation date",
				link: "/guides/features/approximate-account-creation-date",
			},
			{
				text: "Blocking and hiding",
				link: "/guides/blocking-and-hiding-profiles",
			},
			{ text: "Grindr API bypasses", link: "/guides/bypasses" },
		],
	},
	{
		text: "Help and safety",
		items: [
			{ text: "FAQ", link: "/guides/faq" },
			{
				text: "Malware Third-party Grindr Clients advisory (2026-10-22)",
				link: "/guides/security/malware-third-party-grindr-clients-advisory-2026-10-22",
			},
		],
	},
];

function sidebarLinks(items: DefaultTheme.SidebarItem[]): string[] {
	return items.flatMap((item) => [
		...(item.link ? [item.link] : []),
		...sidebarLinks(item.items ?? []),
	]);
}

const guidesPageOrder = guidesSidebar.flatMap((group) =>
	sidebarLinks(group.items ?? []).map((link) => ({
		link,
		section: group.text,
	})),
);

// https://vitepress.dev/reference/site-config
export default defineConfig({
	srcDir: "content",

	cleanUrls: true,

	rewrites: { "generated/:path*": ":path*" },

	transformPageData(pageData) {
		const link = `/${pageData.relativePath.replace(/(index)?\.md$/, "")}`;
		const index = guidesPageOrder.findIndex((page) => page.link === link);
		if (index === -1) return;
		const { section } = guidesPageOrder[index];
		if (guidesPageOrder[index - 1]?.section !== section)
			pageData.frontmatter.prev ??= false;
		if (guidesPageOrder[index + 1]?.section !== section)
			pageData.frontmatter.next ??= false;
	},

	title: "Open Grind",
	description: "Open Grind project documentation and Grindr API reference",
	head: [
		[
			"link",
			{
				rel: "icon",
				type: "image/png",
				href: "/favicon-96x96.png",
				sizes: "96x96",
			},
		],
		["link", { rel: "icon", type: "image/svg+xml", href: "/logo.svg" }],
		["link", { rel: "shortcut icon", href: "/favicon.ico" }],
		[
			"link",
			{
				rel: "apple-touch-icon",
				sizes: "180x180",
				href: "/apple-touch-icon.png",
			},
		],
	],

	themeConfig: {
		// https://vitepress.dev/reference/default-theme-config

		logo: "/logo.svg",

		nav: [
			{ text: "Home", link: "/" },
			{ text: "FAQ", link: "/guides/faq" },
			{ text: "Guides", link: "/guides/features/unlimited-profiles" },
			{ text: "Grindr API", link: "/grindr-api" },
		],

		search: { provider: "local" },

		sidebar: {
			"/guides/": guidesSidebar,
			"/grindr-api/": [
				{
					text: "Grindr API",
					link: "/grindr-api/",
					items: grindrApiReference,
				},
			],
		},

		socialLinks: [
			{
				icon: "git",
				link: "https://git.opengrind.org/open-grind/open-grind/",
			},
		],

		footer: {
			message: "Open Grind is not affiliated with Grindr in any way.",
			copyright:
				'Licensed under the <a href="https://opengrind.org/license">MIT</a> License.',
		},
	},

	vite: { plugins: [icons()], esbuild: { legalComments: "inline" } },

	markdown: {
		config: (md) => {
			md.use(footnote);
		},
	},
});
