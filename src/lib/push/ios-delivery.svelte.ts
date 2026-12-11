import { invoke } from "@tauri-apps/api/core";
import z from "zod";

import { currentPlatform } from "#lib/platform/os.ts";

const iosDeliverySchema = z.enum(["direct", "helper"]).nullable();

type IosDelivery = z.infer<typeof iosDeliverySchema>;

let delivery = $state<IosDelivery>(null);
let hydrated = false;

export async function hydrateIosDelivery(): Promise<void> {
	switch (currentPlatform()) {
		case "ios":
			break;
		case "android":
		case "linux":
		case "macos":
		case "windows":
			return;
	}
	if (hydrated) return;
	delivery = await invoke("push_ios_delivery")
		.then((answer) => iosDeliverySchema.parse(answer))
		.catch(() => null);
	hydrated = true;
}

export function deliversDirectlyOnIos(): boolean {
	return delivery === "direct";
}

export function deliversThroughHelperOnIos(): boolean {
	return delivery === "helper";
}
