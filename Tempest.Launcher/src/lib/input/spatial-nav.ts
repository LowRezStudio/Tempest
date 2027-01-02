// Spatial 2D focus navigation modeled after Rift's FocusNavigator.qml.
// Pure geometry helpers are exported without DOM dependencies so node --test can cover them.

export type Rect = {
	left: number;
	top: number;
	width: number;
	height: number;
};

export type Point = {
	x: number;
	y: number;
};

export type Candidate<T> = {
	item: T;
	center: Point;
};

export const centerOf = (rect: Rect): Point => ({
	x: rect.left + rect.width / 2,
	y: rect.top + rect.height / 2,
});

/**
 * Picks the best directional neighbor using Rift's weighted alignment score
 * (`primary + secondary * 2.5`).
 * @param origin Center point of the currently focused element.
 * @param candidates Focusable candidate items with their center points.
 * @param dx Horizontal movement direction (-1, 0, or 1).
 * @param dy Vertical movement direction (-1, 0, or 1).
 * @param allowOffAxis Whether to include candidates far off the horizontal axis.
 * @returns Best matching candidate item, or null if none exist in that direction.
 */
export function pickBestCandidate<T>(
	origin: Point,
	candidates: readonly Candidate<T>[],
	dx: -1 | 0 | 1,
	dy: -1 | 0 | 1,
	allowOffAxis = false,
): T | null {
	let best: T | null = null;
	let bestScore = Infinity;

	for (const candidate of candidates) {
		const ox = candidate.center.x - origin.x;
		const oy = candidate.center.y - origin.y;

		if (!allowOffAxis && dx !== 0 && Math.abs(oy) > 48) continue;

		const primary = dx !== 0 ? ox * dx : oy * dy;
		const secondary = dx !== 0 ? Math.abs(oy) : Math.abs(ox);
		if (primary <= 1) continue;

		const score = primary + secondary * 2.5;
		if (score < bestScore) {
			best = candidate.item;
			bestScore = score;
		}
	}

	return best;
}

const FOCUSABLE_SELECTOR = [
	"a[href]",
	"button:not(:disabled)",
	"input:not(:disabled):not([type='hidden'])",
	"select:not(:disabled)",
	"textarea:not(:disabled)",
	"[role='tab']:not([aria-disabled='true'])",
	"[role='radio']:not([aria-disabled='true'])",
	"[role='menuitem']:not([aria-disabled='true'])",
	"[tabindex]:not([tabindex='-1'])",
].join(", ");

function isVisible(el: HTMLElement): boolean {
	if (el.hasAttribute("inert") || el.closest("[inert]")) return false;
	if (el.closest("[data-controller-skip]")) return false;
	if (el.getAttribute("aria-hidden") === "true") return false;
	const rect = el.getBoundingClientRect();
	if (rect.width <= 0 || rect.height <= 0) return false;
	const style = getComputedStyle(el);
	return style.visibility !== "hidden" && style.display !== "none";
}

export function getActiveScope(): HTMLElement {
	const dialogs = [...document.querySelectorAll<HTMLElement>("[role='dialog']")].filter(
		(el) => el.getBoundingClientRect().width > 0,
	);
	if (dialogs.length > 0) return dialogs.at(-1)!;

	const popovers = [
		...document.querySelectorAll<HTMLElement>("[data-controller-scope='active']"),
	].filter((el) => el.getBoundingClientRect().width > 0);
	if (popovers.length > 0) return popovers.at(-1)!;

	return document.body;
}

export function collectFocusables(scope: HTMLElement): HTMLElement[] {
	return [...scope.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)].filter(isVisible);
}

export class SpatialNavigator {
	#lateralReturn: HTMLElement | null = null;
	#lateralTarget: HTMLElement | null = null;
	#lateralDirection: -1 | 0 | 1 = 0;
	#lastPoint: Point = { x: 0, y: 0 };

	clearLateral(): void {
		this.#lateralReturn = null;
		this.#lateralTarget = null;
		this.#lateralDirection = 0;
	}

	focus(el: HTMLElement): void {
		const rect = el.getBoundingClientRect();
		this.#lastPoint = centerOf(rect);
		el.focus({ preventScroll: true });
		el.scrollIntoView({ block: "nearest", inline: "nearest", behavior: "smooth" });
	}

	focusNearest(scope: HTMLElement): boolean {
		this.clearLateral();
		const items = collectFocusables(scope);
		if (items.length === 0) return false;

		let best: HTMLElement | null = null;
		let bestDist = Infinity;
		for (const item of items) {
			const c = centerOf(item.getBoundingClientRect());
			const dx = c.x - this.#lastPoint.x;
			const dy = c.y - this.#lastPoint.y;
			const dist = dx * dx + dy * dy;
			if (dist < bestDist) {
				best = item;
				bestDist = dist;
			}
		}

		if (!best) return false;
		this.focus(best);
		return true;
	}

	focusPageEntry(scope: HTMLElement): boolean {
		this.clearLateral();
		const items = collectFocusables(scope);
		if (items.length === 0) return false;

		const preferred = items.find((el) => el.closest("main") !== null) ?? items[0]!;
		this.focus(preferred);
		return true;
	}

	move(dx: -1 | 0 | 1, dy: -1 | 0 | 1): boolean {
		if (dy !== 0) this.clearLateral();

		const scope = getActiveScope();
		const active =
			document.activeElement instanceof HTMLElement ? document.activeElement : null;
		const current = active && scope.contains(active) && isVisible(active) ? active : null;

		if (!current) {
			return this.focusNearest(scope);
		}

		// Undo the previous sideways jump so returning from the News/Social column lands on the same card.
		if (
			dx !== 0 &&
			this.#lateralReturn &&
			this.#lateralDirection !== 0 &&
			dx === -this.#lateralDirection &&
			this.#lateralReturn.isConnected &&
			scope.contains(this.#lateralReturn) &&
			isVisible(this.#lateralReturn) &&
			current === this.#lateralTarget
		) {
			const returnTarget = this.#lateralReturn;
			const curCenter = centerOf(current.getBoundingClientRect());
			const retCenter = centerOf(returnTarget.getBoundingClientRect());
			if ((dx > 0 && retCenter.x > curCenter.x) || (dx < 0 && retCenter.x < curCenter.x)) {
				this.clearLateral();
				this.focus(returnTarget);
				return true;
			}
		}

		const candidates: Candidate<HTMLElement>[] = collectFocusables(scope)
			.filter((el) => el !== current)
			.map((item) => ({ item, center: centerOf(item.getBoundingClientRect()) }));

		const origin = centerOf(current.getBoundingClientRect());
		let best = pickBestCandidate(origin, candidates, dx, dy, false);
		if (!best && dx !== 0) {
			best = pickBestCandidate(origin, candidates, dx, dy, true);
		}

		if (best) {
			if (dx !== 0) {
				this.#lateralReturn = current;
				this.#lateralTarget = best;
				this.#lateralDirection = dx;
			}
			this.focus(best);
			return true;
		}
		return false;
	}
}
