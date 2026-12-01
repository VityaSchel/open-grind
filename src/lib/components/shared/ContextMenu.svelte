<script lang="ts">
	import {
		computePosition,
		flip,
		offset,
		type Placement,
		shift,
		type VirtualElement,
	} from "@floating-ui/dom";
	import { type Snippet, untrack } from "svelte";

	import { dismissOnBackGesture } from "#lib/platform/back-gesture-event.svelte.ts";
	import { registerModal } from "#lib/platform/modal-presence.svelte.ts";
	import { followViewportResizes } from "#lib/util/follow-viewport-resizes.ts";
	import { safeAreaInsets } from "#lib/util/safe-area.ts";

	let {
		anchor,
		style,
		content,
		onClose,
		isOut = false,
		selectable = false,
		header,
		children,
	}: {
		anchor: VirtualElement;
		style?: string;
		onClose: () => void;
		isOut?: boolean;
		selectable?: boolean;
		content: Snippet<[boolean]>;
		header?: Snippet;
		children?: Snippet;
	} = $props();

	const VIEWPORT_SETTLE_MS = 500;
	const EDGE_GAP_PX = 8;

	const preferredPlacement: Placement = $derived(
		isOut ? "left-start" : "right-start",
	);
	const fallbackPlacements: Placement[] = $derived(
		isOut
			? ["right-start", "bottom-end", "top-end"]
			: ["left-start", "bottom-start", "top-start"],
	);

	let contextMenuDialog: HTMLDialogElement | null = $state(null);
	let contextMenuList: HTMLDivElement | null = $state(null);
	let contextMenuListPosition = $state({ x: 0, y: 0 });
	let liftedBox = $state(untrack(() => anchor.getBoundingClientRect()));
	let pressStartedOnScrim = false;

	dismissOnBackGesture({
		active: () => true,
		dismiss: () => contextMenuDialog?.close(),
	});

	$effect(registerModal);

	function safeAreaPadding() {
		const { top, right, bottom, left } = safeAreaInsets();
		return {
			top: top + EDGE_GAP_PX,
			right: right + EDGE_GAP_PX,
			bottom: bottom + EDGE_GAP_PX,
			left: left + EDGE_GAP_PX,
		};
	}

	$effect(() => {
		const list = contextMenuList;
		if (!list) return;
		const place = () => {
			liftedBox = anchor.getBoundingClientRect();
			const padding = safeAreaPadding();
			computePosition(anchor, list, {
				placement: preferredPlacement,
				middleware: [
					offset(({ placement }) => ({
						mainAxis: EDGE_GAP_PX,
						alignmentAxis:
							placement.startsWith("left") ||
							placement.startsWith("right")
								? -(
										list.querySelector<HTMLElement>(
											"[data-slot='context-menu-panel']",
										)?.offsetTop ?? 0
									)
								: 0,
					})),
					flip({
						fallbackPlacements,
						fallbackStrategy: "bestFit",
						padding,
					}),
					shift({ padding, crossAxis: true }),
				],
				strategy: "fixed",
			})
				.then(({ x, y }) => {
					contextMenuListPosition = { x, y };
				})
				.catch((error) => console.error(error));
		};
		place();
		return followViewportResizes({
			settleMs: VIEWPORT_SETTLE_MS,
			onFrame: place,
		});
	});

	function focusFirstShownItem(dialog: HTMLDialogElement) {
		const items = dialog.querySelectorAll<HTMLElement>("[role='menuitem']");
		[...items]
			.find(
				(item) =>
					!("checkVisibility" in item) || item.checkVisibility(),
			)
			?.focus();
	}

	$effect(() => {
		if (contextMenuDialog instanceof HTMLDialogElement) {
			contextMenuDialog.showModal();
			focusFirstShownItem(contextMenuDialog);
		}
	});
</script>

<dialog
	class="menu-scrim fixed top-0 left-0 z-9999 size-full max-h-none max-w-none bg-transparent select-none"
	bind:this={contextMenuDialog}
	onpointerdown={(event) => {
		pressStartedOnScrim = event.target === contextMenuDialog;
	}}
	onmousedown={(event) => {
		const startedOnScrim = pressStartedOnScrim;
		pressStartedOnScrim = false;
		if (
			startedOnScrim &&
			event.currentTarget === contextMenuDialog &&
			event.currentTarget === event.target
		) {
			contextMenuDialog.close();
		}
	}}
	onclose={(event) => {
		if (event.currentTarget.isConnected) onClose();
	}}
	onkeydown={(event) => {
		if (event.key !== "Tab") return;
		event.preventDefault();
		event.currentTarget.close();
	}}
>
	<div
		class="pointer-events-none absolute *:pointer-events-auto"
		style:left="{liftedBox.x}px"
		style:top="{liftedBox.y}px"
		style:width="{liftedBox.width}px"
		style:height="{liftedBox.height}px"
		{style}
		inert={!selectable}
	>
		{@render content(true)}
	</div>
	<div
		bind:this={contextMenuList}
		data-slot="context-menu-list"
		class="fixed flex flex-col"
		style:left="{contextMenuListPosition.x}px"
		style:top="{contextMenuListPosition.y}px"
	>
		{@render header?.()}
		{@render children?.()}
	</div>
</dialog>
