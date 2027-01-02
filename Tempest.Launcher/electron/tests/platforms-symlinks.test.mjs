// oxlint-disable import/no-relative-parent-imports, typescript/no-floating-promises
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { afterEach, describe, it } from "node:test";
import { canonicalPath, createInstallCollector, keyOf, sweep } from "../src/platforms-scan.ts";

const tempDirs = [];

function makeTempDir() {
	const dir = fs.mkdtempSync(path.join(os.tmpdir(), "tempest-symlinks-"));
	tempDirs.push(dir);
	return dir;
}

function makeMockInstall(dir) {
	fs.mkdirSync(path.join(dir, "Binaries", "Win64"), { recursive: true });
	fs.mkdirSync(path.join(dir, "Engine"), { recursive: true });
	fs.writeFileSync(path.join(dir, "Binaries", "Win64", "Paladins.exe"), "");
}

afterEach(() => {
	while (tempDirs.length > 0) {
		fs.rmSync(tempDirs.pop(), { recursive: true, force: true });
	}
});

describe("platforms symlink deduplication", () => {
	it("resolves symlinks and real directories to the same canonical path and key", async () => {
		const root = makeTempDir();
		const realDir = path.join(root, "real-install");
		const linkDir = path.join(root, "linked-install");
		makeMockInstall(realDir);
		fs.symlinkSync(realDir, linkDir, "dir");

		const expected = await canonicalPath(realDir);
		assert.equal(await canonicalPath(linkDir), expected);
		assert.equal(await keyOf(linkDir), await keyOf(realDir));
	});

	it("deduplicates two symlinks pointing at the same game folder", async () => {
		const root = makeTempDir();
		const realDir = path.join(root, "real-install");
		const linkA = path.join(root, "link-a");
		const linkB = path.join(root, "link-b");
		makeMockInstall(realDir);
		fs.symlinkSync(realDir, linkA, "dir");
		fs.symlinkSync(realDir, linkB, "dir");

		const collector = await createInstallCollector();
		assert.equal(await collector.add(linkA, "steam"), true);
		assert.equal(await collector.add(linkB, "folder"), true);
		assert.equal(await collector.add(realDir, "folder"), true);

		const installs = collector.values();
		assert.equal(installs.length, 1);
		assert.equal(installs[0].path, await canonicalPath(realDir));
		assert.equal(installs[0].canonicalPath, await canonicalPath(realDir));
		assert.equal(installs[0].source, "steam");
		assert.equal(installs[0].alreadyKnown, false);
	});

	it("marks an install as alreadyKnown when a known path is a symlink to it", async () => {
		const root = makeTempDir();
		const realDir = path.join(root, "real-install");
		const knownLink = path.join(root, "known-link");
		makeMockInstall(realDir);
		fs.symlinkSync(realDir, knownLink, "dir");

		const collector = await createInstallCollector([knownLink]);
		assert.equal(await collector.add(realDir, "steam"), true);

		const installs = collector.values();
		assert.equal(installs.length, 1);
		assert.equal(installs[0].alreadyKnown, true);
		assert.equal(installs[0].canonicalPath, await canonicalPath(realDir));
	});

	it("guards sweep against circular directory symlinks", async () => {
		const root = makeTempDir();
		const gamesDir = path.join(root, "Games");
		const realInstall = path.join(gamesDir, "Paladins");
		const loopLink = path.join(gamesDir, "GamesLoop");
		makeMockInstall(realInstall);
		fs.symlinkSync(gamesDir, loopLink, "dir");

		const collector = await createInstallCollector();
		const visited = new Set();
		await sweep(gamesDir, 0, Date.now() + 5000, (dir) => collector.add(dir, "folder"), visited);

		const installs = collector.values();
		assert.equal(installs.length, 1);
		assert.equal(installs[0].canonicalPath, await canonicalPath(realInstall));
	});
});
