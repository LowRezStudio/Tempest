// oxlint-disable import/no-relative-parent-imports, typescript/no-floating-promises
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { pickBestCandidate } from "../../src/lib/input/spatial-nav.ts";

describe("spatial-nav pickBestCandidate", () => {
	const origin = { x: 100, y: 100 };

	it("picks the nearest aligned neighbor in the requested direction", () => {
		const candidates = [
			{ item: "right-near", center: { x: 250, y: 105 } },
			{ item: "right-far", center: { x: 450, y: 100 } },
			{ item: "left", center: { x: 20, y: 100 } },
			{ item: "down", center: { x: 100, y: 260 } },
		];

		assert.equal(pickBestCandidate(origin, candidates, 1, 0), "right-near");
		assert.equal(pickBestCandidate(origin, candidates, -1, 0), "left");
		assert.equal(pickBestCandidate(origin, candidates, 0, 1), "down");
		assert.equal(pickBestCandidate(origin, candidates, 0, -1), null);
	});

	it("filters out far off-axis candidates unless allowOffAxis is true", () => {
		const candidates = [{ item: "right-low", center: { x: 260, y: 220 } }];

		assert.equal(pickBestCandidate(origin, candidates, 1, 0, false), null);
		assert.equal(pickBestCandidate(origin, candidates, 1, 0, true), "right-low");
	});

	it("penalizes off-axis distance by 2.5x relative to primary axis", () => {
		const candidates = [
			// primary=100, secondary=40 => score = 100 + 100 = 200
			{ item: "skewed-close", center: { x: 200, y: 140 } },
			// primary=150, secondary=0 => score = 150
			{ item: "aligned-further", center: { x: 250, y: 100 } },
		];

		assert.equal(pickBestCandidate(origin, candidates, 1, 0), "aligned-further");
	});
});
