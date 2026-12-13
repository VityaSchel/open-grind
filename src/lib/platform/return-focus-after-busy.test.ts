// @vitest-environment jsdom

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { HOVER_POINTER_ROOT_ATTRIBUTE } from "./hover-pointer";
import { returnFocusAfterBusy } from "./return-focus-after-busy";

const root = document.documentElement;

let release: () => void;

beforeEach(() => {
	release = returnFocusAfterBusy();
	root.toggleAttribute(HOVER_POINTER_ROOT_ATTRIBUTE, true);
});

afterEach(() => {
	release();
	vi.restoreAllMocks();
	document.body.replaceChildren();
	root.removeAttribute(HOVER_POINTER_ROOT_ATTRIBUTE);
});

function form() {
	document.body.innerHTML = `
		<fieldset><button>Save</button><input /></fieldset>
		<button id="elsewhere">Elsewhere</button>
	`;
	return {
		fieldset: document.querySelector("fieldset")!,
		save: document.querySelector("button")!,
		field: document.querySelector("input")!,
		elsewhere: document.querySelector<HTMLElement>("#elsewhere")!,
	};
}

type Busy = {
	control: HTMLButtonElement | HTMLFieldSetElement;
	focused: HTMLElement;
};

const observed = () => Promise.resolve();

// Browsers drop focus from a control as it becomes disabled; jsdom keeps it.
async function becomeBusy({ control, focused }: Busy) {
	focused.focus();
	control.disabled = true;
	await observed();
	focused.dispatchEvent(new FocusEvent("focusout", { bubbles: true }));
	vi.spyOn(document, "activeElement", "get").mockReturnValue(document.body);
	return vi.spyOn(focused, "focus");
}

const nextFrame = () =>
	new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));

async function finish({ control }: Pick<Busy, "control">) {
	control.disabled = false;
	await observed();
	await nextFrame();
}

describe("returnFocusAfterBusy", () => {
	it("returns focus to a button that disabled itself", async () => {
		const { save } = form();
		const refocus = await becomeBusy({ control: save, focused: save });

		await finish({ control: save });

		expect(refocus).toHaveBeenCalledExactlyOnceWith({
			preventScroll: true,
		});
	});

	it("returns focus to a button in a fieldset that was disabled", async () => {
		const { fieldset, save } = form();
		const refocus = await becomeBusy({ control: fieldset, focused: save });

		await finish({ control: fieldset });

		expect(refocus).toHaveBeenCalledOnce();
	});

	it("leaves focus where it moved meanwhile", async () => {
		const { save, elsewhere } = form();
		const refocus = await becomeBusy({ control: save, focused: save });
		elsewhere.focus();

		await finish({ control: save });

		expect(refocus).not.toHaveBeenCalled();
	});

	it("leaves a button alone whose dialog closes as its request ends", async () => {
		document.body.innerHTML = `<div role="alertdialog" data-state="open"><fieldset><button>Join</button></fieldset></div>`;
		const dialog =
			document.querySelector<HTMLElement>("[role=alertdialog]")!;
		const fieldset = document.querySelector("fieldset")!;
		const join = document.querySelector("button")!;
		const refocus = await becomeBusy({ control: fieldset, focused: join });

		fieldset.disabled = false;
		dialog.dataset.state = "closed";
		await observed();
		await nextFrame();

		expect(refocus).not.toHaveBeenCalled();
	});

	it("leaves a button alone that left the page as its request ended", async () => {
		const { save, fieldset } = form();
		const refocus = await becomeBusy({ control: fieldset, focused: save });

		fieldset.disabled = false;
		fieldset.remove();
		await observed();
		await nextFrame();

		expect(refocus).not.toHaveBeenCalled();
	});

	it("leaves a button alone that lost focus before it was disabled", async () => {
		const { save } = form();
		save.focus();
		save.blur();
		const refocus = vi.spyOn(save, "focus");

		save.disabled = true;
		await observed();
		await finish({ control: save });

		expect(refocus).not.toHaveBeenCalled();
	});

	it("returns to a text field while a mouse or touchpad is in use", async () => {
		const { fieldset, field } = form();
		const refocus = await becomeBusy({ control: fieldset, focused: field });

		await finish({ control: fieldset });

		expect(refocus).toHaveBeenCalledOnce();
	});

	it("keeps the soft keyboard closed on a touch screen", async () => {
		const { fieldset, field } = form();
		root.removeAttribute(HOVER_POINTER_ROOT_ATTRIBUTE);
		const refocus = await becomeBusy({ control: fieldset, focused: field });

		await finish({ control: fieldset });

		expect(refocus).not.toHaveBeenCalled();
	});
});
