import z from "zod";

export const notificationModeSchema = z.enum(["slow", "fast"]);

export type NotificationMode = z.infer<typeof notificationModeSchema>;

export const fastSourceSchema = z.enum(["addon", "relay"]);

export type FastSource = z.infer<typeof fastSourceSchema>;

export type DeliveryOption = FastSource | "slow";

export const pushServerSchema = z.object({
	host: z.string().min(1),
	official: z.boolean(),
	privacyPolicy: z.string().min(1).nullable(),
});

export type PushServer = z.infer<typeof pushServerSchema>;

export const relayBreakSchema = z.enum([
	"endpoint-changed",
	"unregistered",
	"distributor-gone",
	"relay-key-changed",
	"account-changed",
	"record-gone",
	"credential-rejected",
]);

export type RelayBreak = z.infer<typeof relayBreakSchema>;

export const relayStopSchema = z.enum([
	"unverified",
	"outdated",
	"server-changed",
]);

export type RelayStop = z.infer<typeof relayStopSchema>;

export const relayStatusSchema = z.object({
	paired: z.boolean(),
	broken: relayBreakSchema.nullable(),
	stopped: relayStopSchema.nullable().default(null),
});

export type RelayStatus = z.infer<typeof relayStatusSchema>;

export const pushCategorySchema = z.object({
	category: z.enum(["messages", "taps"]),
	enabled: z.boolean(),
	systemBlocked: z.boolean(),
});

export type PushCategory = z.infer<typeof pushCategorySchema>;

export type PushCategoryName = PushCategory["category"];

export type Announcement = {
	category: PushCategoryName;
	tag: string;
	messageId: string | null;
	title: string;
	body: string;
	deeplink: string;
};

export const notificationPermissionSchema = z.object({
	granted: z.boolean(),
	state: z
		.enum(["granted", "denied", "prompt", "prompt-with-rationale"])
		.catch("denied"),
});

export type NotificationPermission = z.infer<
	typeof notificationPermissionSchema
>;

export const TAP_TAG_PREFIX = "tap:";

export const shownConversationsSchema = z.string().array();

export const pushTokenSchema = z.object({
	token: z.string().min(1),
	vendorProvidedIdentifier: z.string().min(1),
});

export type PushToken = z.infer<typeof pushTokenSchema>;

export const relaySetupStageSchema = z.enum([
	"checking-server",
	"waiting-for-distributor",
	"sending-proof",
	"waiting-for-proof",
	"waiting-for-token",
]);

export type RelaySetupStage = z.infer<typeof relaySetupStageSchema>;

export const pushSignalSchema = z.object({
	deeplinkPending: z.boolean(),
	tokenChanged: z.boolean(),
	setupStage: relaySetupStageSchema.nullable().catch(null),
});

export type PushSignal = z.infer<typeof pushSignalSchema>;

export const pushErrorSchema = z.object({
	reason: z.enum([
		"unsupportedPlatform",
		"addonUnavailable",
		"addonDisabled",
		"addonUntrusted",
		"addonRefused",
		"addonOutdated",
		"addonHidden",
		"addonTurnedOff",
		"addonBlocked",
		"untrustedCaller",
		"timedOut",
		"firebaseUnavailable",
		"tokenFailed",
		"deleteFailed",
		"malformedToken",
		"fastUnconfigured",
		"relayNoDistributor",
		"relayDistributorUnavailable",
		"relayActionRequired",
		"relayVapidRequired",
		"relayNetwork",
		"relayRegistrationFailed",
		"relayTimedOut",
		"relayCancelled",
		"relaySetupLost",
		"relayUnpaired",
		"relayRegisterFailed",
		"relayAccountChanged",
		"relayServerUnavailable",
		"relayServerUnverified",
		"relayServerOutdated",
		"relayServerRefused",
		"relayDestinationRejected",
		"relayDestinationFull",
		"relayEnrollmentExists",
		"apnsRegistrationFailed",
		"failed",
	]),
	detail: z.string().nullish(),
});

export type PushErrorReason = z.infer<typeof pushErrorSchema>["reason"];
