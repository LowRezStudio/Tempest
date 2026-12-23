// oxlint-disable import/no-relative-parent-imports, typescript/no-floating-promises
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { planServerMods } from "../../src/lib/utils/serverMods.ts";

const hash = "ab".repeat(32);
const gate = { id: "frozen-gate", name: "Frozen Gate", version: "2.3.0", sha256: hash };
const installed = (changes = {}) => ({
	Id: "frozen-gate",
	Name: "Frozen Gate",
	Version: "2.3.0",
	Enabled: true,
	PackageHash: hash,
	...changes,
});
const actions = (steps) => steps.map((step) => `${step.action} ${step.id}`);

describe("planServerMods", () => {
	it("asks for nothing when the server's copy is enabled", () => {
		assert.deepEqual(planServerMods([gate], [installed()]), []);
		assert.deepEqual(planServerMods([gate], [installed({ PackageHash: "" })]), []);
		assert.deepEqual(planServerMods([], [installed()]), []);
	});

	it("installs, updates and turns on what differs", () => {
		assert.deepEqual(actions(planServerMods([gate], [])), ["install frozen-gate"]);
		assert.deepEqual(actions(planServerMods([gate], [installed({ Enabled: false })])), [
			"enable frozen-gate",
		]);
		const [older] = planServerMods([gate], [installed({ Version: "3.0.0", Enabled: false })]);
		assert.equal(older.action, "update");
		assert.equal(older.installedVersion, "3.0.0");
		assert.deepEqual(
			actions(planServerMods([gate], [installed({ PackageHash: "cd".repeat(32) })])),
			["update frozen-gate"],
		);
	});

	it("turns incompatible mods off first, whichever of the two says so", () => {
		const hud = installed({ Id: "hud", Name: "HUD", Version: "1.0.0" });
		const declared = (requirement) => new Map([["frozen-gate", [{ id: "hud", requirement }]]]);
		assert.deepEqual(actions(planServerMods([gate], [hud], declared("<2"))), [
			"disable hud",
			"install frozen-gate",
		]);
		assert.deepEqual(actions(planServerMods([gate], [hud], declared(">=2"))), [
			"install frozen-gate",
		]);
		const refusing = { ...hud, Incompatible: [{ Id: "frozen-gate", Requirement: "^2.0" }] };
		assert.deepEqual(actions(planServerMods([gate], [installed(), refusing])), ["disable hud"]);
		assert.deepEqual(
			planServerMods([gate], [installed(), { ...refusing, Enabled: false }]),
			[],
		);
		const own = installed({ Incompatible: [{ Id: "hud", Requirement: "" }] });
		assert.deepEqual(planServerMods([gate], [own, hud])[0].conflictsWith, ["Frozen Gate"]);
	});
});
