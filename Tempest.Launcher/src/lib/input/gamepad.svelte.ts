// Standard Gamepad API navigation loop with Rift-inspired repeat timing,
// modal scoping, quick Play/Stop (X), tab cycling (LB/RB), and automatic glyph family detection.
import { goto } from "$app/navigation";
import { page } from "$app/state";
import { goBack } from "$lib/stores/navigation";
import { openInstanceWizard } from "$lib/stores/ui.svelte";
import { getActiveScope, SpatialNavigator } from "./spatial-nav";

export type ControllerFamily = "xbox" | "playstation" | "nintendo";

export const gamepadState = $state<{
	connected: boolean;
	active: boolean;
	family: ControllerFamily;
}>({
	connected: false,
	active: false,
	family: "xbox",
});

const STICK_DEADZONE = 0.45;
const SCROLL_DEADZONE = 0.25;
const REPEAT_DELAY_MS = 380;
const REPEAT_INTERVAL_MS = 120;

const navigator = new SpatialNavigator();

function detectFamily(id: string): ControllerFamily {
	const lower = id.toLowerCase();
	if (/dualsense|dualshock|sony|playstation|\bps[345]\b/.test(lower)) return "playstation";
	if (/nintendo|joy-con|pro controller|switch/.test(lower)) return "nintendo";
	return "xbox";
}

function setControllerActive(active: boolean): void {
	if (gamepadState.active === active) return;
	gamepadState.active = active;
	if (typeof document !== "undefined") {
		if (active) document.documentElement.dataset.controllerNav = "1";
		else delete document.documentElement.dataset.controllerNav;
	}
}

function findScrollContainer(start: Element | null): HTMLElement | null {
	let node: Element | null = start;
	while (node) {
		if (node instanceof HTMLElement) {
			const style = getComputedStyle(node);
			if (
				(style.overflowY === "auto" || style.overflowY === "scroll") &&
				node.scrollHeight > node.clientHeight + 4
			) {
				return node;
			}
		}
		node = node.parentElement;
	}
	return document.querySelector<HTMLElement>("main .overflow-y-auto");
}

function isOverlayOpen(): boolean {
	return getActiveScope() !== document.body;
}

function activateFocused(): void {
	const active = document.activeElement;
	if (!(active instanceof HTMLElement) || active === document.body) {
		navigator.focusNearest(getActiveScope());
		return;
	}
	active.click();
}

function handleBack(): void {
	if (isOverlayOpen()) {
		document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
		return;
	}
	const active = document.activeElement;
	if (
		active instanceof HTMLInputElement ||
		active instanceof HTMLTextAreaElement ||
		active instanceof HTMLSelectElement
	) {
		active.blur();
		return;
	}
	if (page.url.pathname !== "/") {
		goBack(page.url.pathname.startsWith("/browse/") ? "/browse" : "/");
	}
}

function handleQuickPlay(): void {
	const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
	const cardPlay = active
		?.closest("article")
		?.querySelector<HTMLButtonElement>("[data-controller-play]");
	if (cardPlay) {
		cardPlay.click();
		return;
	}
	const pagePlay = document.querySelector<HTMLButtonElement>("main [data-controller-play]");
	pagePlay?.click();
}

function cycleTabs(direction: -1 | 1): void {
	const scope = getActiveScope();
	// Inside an open dialog/popover or on an instance detail page, cycle its own tablist first.
	const tablists =
		scope !== document.body
			? [...scope.querySelectorAll<HTMLElement>("[role='tablist']")]
			: [...document.querySelectorAll<HTMLElement>("main [role='tablist']")];

	if (tablists.length > 0) {
		const tabs = [...tablists[0]!.querySelectorAll<HTMLElement>("[role='tab']")].filter(
			(el) => el.getBoundingClientRect().width > 0,
		);
		if (tabs.length >= 2) {
			const currentIndex = tabs.findIndex(
				(t) =>
					t.getAttribute("aria-selected") === "true" ||
					t.getAttribute("data-state") === "active",
			);
			const nextIndex = (Math.max(0, currentIndex) + direction + tabs.length) % tabs.length;
			tabs[nextIndex]?.click();
			return;
		}
	}

	if (scope !== document.body) return;

	const routes = ["/", "/browse", "/news", "/settings"];
	const currentPath = page.url.pathname.startsWith("/instance/")
		? "/"
		: page.url.pathname.startsWith("/browse/")
			? "/browse"
			: page.url.pathname;
	const idx = routes.indexOf(currentPath);
	const nextIdx = (Math.max(0, idx) + direction + routes.length) % routes.length;
	void goto(routes[nextIdx]!);
}

function dispatchButton(index: number): void {
	setControllerActive(true);
	switch (index) {
		case 0: {
			// A / Cross
			activateFocused();
			break;
		}
		case 1: {
			// B / Circle
			handleBack();
			break;
		}
		case 2: {
			// X / Square
			handleQuickPlay();
			break;
		}
		case 3: {
			// Y / Triangle
			if (page.url.pathname === "/" && !isOverlayOpen()) {
				openInstanceWizard();
			}
			break;
		}
		case 4: {
			// LB / L1
			cycleTabs(-1);
			break;
		}
		case 5: {
			// RB / R1
			cycleTabs(1);
			break;
		}
		case 8: {
			// Select / View / Share
			if (!isOverlayOpen()) void goto("/downloads");
			break;
		}
		case 9: {
			// Start / Menu / Options
			if (!isOverlayOpen()) {
				void goto(page.url.pathname === "/settings" ? "/" : "/settings");
			}
			break;
		}
	}
}

export function initGamepadNavigation(): () => void {
	if (typeof window === "undefined") return () => {};

	let rafId: number | null = null;
	const lastButtons = new Map<number, boolean[]>();
	let lastDx = 0;
	let lastDy = 0;
	let nextRepeatAt = 0;
	let lastPointerX: number | null = null;
	let lastPointerY: number | null = null;

	const poll = (now: number) => {
		const pads = globalThis.navigator.getGamepads?.() ?? [];
		const connected = pads.filter((p): p is Gamepad => !!p && p.connected);

		gamepadState.connected = connected.length > 0;
		if (connected.length === 0) {
			rafId = null;
			return;
		}

		gamepadState.family = detectFamily(connected[0]!.id);

		let horizontal = 0;
		let vertical = 0;
		let scrollY = 0;

		for (const pad of connected) {
			const prev = lastButtons.get(pad.index) ?? [];
			const curr = pad.buttons.map((b) => b.pressed);
			lastButtons.set(pad.index, curr);

			for (const idx of [0, 1, 2, 3, 4, 5, 8, 9]) {
				if (curr[idx] && !prev[idx]) {
					dispatchButton(idx);
				}
			}

			if (curr[14]) horizontal -= 1;
			if (curr[15]) horizontal += 1;
			if (curr[12]) vertical -= 1;
			if (curr[13]) vertical += 1;

			const lx = pad.axes[0] ?? 0;
			const ly = pad.axes[1] ?? 0;
			if (Math.abs(lx) >= STICK_DEADZONE) horizontal += lx > 0 ? 1 : -1;
			if (Math.abs(ly) >= STICK_DEADZONE) vertical += ly > 0 ? 1 : -1;

			const ry = pad.axes[3] ?? 0;
			if (Math.abs(ry) >= SCROLL_DEADZONE) scrollY += ry;
		}

		// Strongest axis wins so diagonal stick pushes stay predictable.
		if (horizontal !== 0 && vertical !== 0) {
			if (Math.abs(horizontal) >= Math.abs(vertical)) vertical = 0;
			else horizontal = 0;
		}

		const dx = horizontal === 0 ? 0 : horizontal > 0 ? 1 : -1;
		const dy = vertical === 0 ? 0 : vertical > 0 ? 1 : -1;

		if (dx !== lastDx || dy !== lastDy) {
			lastDx = dx;
			lastDy = dy;
			if (dx !== 0 || dy !== 0) {
				setControllerActive(true);
				navigator.move(dx, dy);
				nextRepeatAt = now + REPEAT_DELAY_MS;
			}
		} else if ((dx !== 0 || dy !== 0) && now >= nextRepeatAt) {
			setControllerActive(true);
			navigator.move(dx, dy);
			nextRepeatAt = now + REPEAT_INTERVAL_MS;
		}

		if (scrollY !== 0) {
			setControllerActive(true);
			const scroller = findScrollContainer(document.activeElement);
			if (scroller) {
				scroller.scrollTop += scrollY * 14;
			}
		}

		rafId = requestAnimationFrame(poll);
	};

	const ensureLoop = () => {
		rafId ??= requestAnimationFrame(poll);
	};

	const onConnected = (event: GamepadEvent) => {
		gamepadState.connected = true;
		gamepadState.family = detectFamily(event.gamepad.id);
		ensureLoop();
	};

	const onDisconnected = (event: GamepadEvent) => {
		lastButtons.delete(event.gamepad.index);
		const remaining = (globalThis.navigator.getGamepads?.() ?? []).filter(
			(p): p is Gamepad => !!p && p.connected,
		);
		gamepadState.connected = remaining.length > 0;
		if (remaining.length === 0) {
			setControllerActive(false);
		}
	};

	const onPointerDown = () => setControllerActive(false);
	const onPointerMove = (event: PointerEvent) => {
		if (lastPointerX === null || lastPointerY === null) {
			lastPointerX = event.clientX;
			lastPointerY = event.clientY;
			return;
		}
		const dist = Math.hypot(event.clientX - lastPointerX, event.clientY - lastPointerY);
		if (dist > 6) {
			lastPointerX = event.clientX;
			lastPointerY = event.clientY;
			setControllerActive(false);
		}
	};

	window.addEventListener("gamepadconnected", onConnected);
	window.addEventListener("gamepaddisconnected", onDisconnected);
	window.addEventListener("pointerdown", onPointerDown, true);
	window.addEventListener("pointermove", onPointerMove, { passive: true });

	if ((globalThis.navigator.getGamepads?.() ?? []).some((p) => p?.connected)) {
		gamepadState.connected = true;
		ensureLoop();
	}

	return () => {
		if (rafId !== null) cancelAnimationFrame(rafId);
		window.removeEventListener("gamepadconnected", onConnected);
		window.removeEventListener("gamepaddisconnected", onDisconnected);
		window.removeEventListener("pointerdown", onPointerDown, true);
		window.removeEventListener("pointermove", onPointerMove);
		delete document.documentElement.dataset.controllerNav;
	};
}
