import type { PlainMessageKey } from "#lib/i18n/index.ts";

type PushFailure =
	| "enable"
	| "disable"
	| "enableFastMode"
	| "switchToSlowMode"
	| "relayNoDistributor"
	| "relayActionRequired"
	| "relayServerUnavailable"
	| "relayServerUnverified"
	| "relayDestinationRejected"
	| "relayDestinationFull"
	| "relayEnrollmentExists"
	| "apnsRegistrationFailed"
	| "relayStopped"
	| "relayStoppedUnverified"
	| "relayStoppedOutdated"
	| "relayStoppedServerChanged"
	| "relayStoppedAction"
	| "relayUpdateAction";

export const pushFailures = {
	enable: "updates.push.errors.enableFailed",
	disable: "updates.push.errors.disableFailed",
	enableFastMode: "updates.push.errors.enableFastModeFailed",
	switchToSlowMode: "updates.push.errors.switchToSlowModeFailed",
	relayNoDistributor: "updates.push.errors.relayNoDistributor",
	relayActionRequired: "updates.push.errors.relayActionRequired",
	relayServerUnavailable: "updates.push.errors.relayServerUnavailable",
	relayServerUnverified: "updates.push.errors.relayServerUnverified",
	relayDestinationRejected: "updates.push.errors.relayDestinationRejected",
	relayDestinationFull: "updates.push.errors.relayDestinationFull",
	relayEnrollmentExists: "updates.push.errors.relayEnrollmentExists",
	apnsRegistrationFailed: "updates.push.errors.apnsRegistrationFailed",
	relayStopped: "updates.push.errors.relayStopped",
	relayStoppedUnverified: "updates.push.errors.relayStoppedUnverified",
	relayStoppedOutdated: "updates.push.errors.relayStoppedOutdated",
	relayStoppedServerChanged: "updates.push.errors.relayStoppedServerChanged",
	relayStoppedAction: "updates.push.errors.relayStoppedAction",
	relayUpdateAction: "updates.push.errors.relayUpdateAction",
} as const satisfies Record<PushFailure, PlainMessageKey>;
