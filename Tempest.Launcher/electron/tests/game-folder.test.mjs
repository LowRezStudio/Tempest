// oxlint-disable import/no-relative-parent-imports, typescript/no-floating-promises
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { gameFolderOf, isAddedInstance, normalizePath } from "../../src/lib/utils/gameFolder.ts";

describe("gameFolderOf", () => {
	it("strips the own folder of an added instance", () => {
		assert.equal(
			gameFolderOf("C:\\Games\\8.1\\.tempest\\instances\\1f2e3d4c"),
			"C:\\Games\\8.1",
		);
		assert.equal(gameFolderOf("/games/8.1/.tempest/instances/1f2e3d4c"), "/games/8.1");
	});

	it("leaves a game folder as it is", () => {
		for (const path of ["C:\\Games\\8.1", "/games/instances/8.1", "/games/.tempest/8.1", ""]) {
			assert.equal(gameFolderOf(path), path);
			assert.equal(isAddedInstance(path), false);
		}
	});
});

it("normalizePath treats every spelling of a folder the same", () => {
	assert.equal(normalizePath(" C:\\Games/8.1\\ "), normalizePath("c:/games/8.1"));
});
