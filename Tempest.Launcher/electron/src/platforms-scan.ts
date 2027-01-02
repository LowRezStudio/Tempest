// Pure filesystem helpers for Paladins discovery and symlink-safe deduplication.
// Kept free of Electron imports so node --test can exercise them directly.
import fs from "node:fs";
import path from "node:path";
import type { FoundInstallation, InstallationSource } from "./ipc/contract.js";

export async function exists(p: string): Promise<boolean> {
	try {
		await fs.promises.access(p);
		return true;
	} catch {
		return false;
	}
}

function isFilePath(value: string): boolean {
	const lower = value.toLowerCase();
	return lower.endsWith(".exe") || lower.endsWith(".dll");
}

/**
 * Walks up from the instance path until a folder with Binaries and Engine is found.
 * @param instancePath Instance path to start from.
 * @returns The game folder, or `null` when none exists.
 */
export async function resolveGameFolder(instancePath: string): Promise<string | null> {
	let current = isFilePath(instancePath) ? path.dirname(instancePath) : instancePath;
	while (true) {
		if (
			(await exists(path.join(current, "Binaries"))) &&
			(await exists(path.join(current, "Engine")))
		) {
			return current;
		}
		const parent = path.dirname(current);
		if (parent === current) return null;
		current = parent;
	}
}

/**
 * Resolves symlinks and strips trailing separators so every spelling of a folder matches.
 * @param p Path to canonicalize.
 * @returns The canonical real path (or resolved path if realpath fails).
 */
export async function canonicalPath(p: string): Promise<string> {
	const resolved = path.resolve(p);
	const real = await fs.promises.realpath(resolved).catch(() => resolved);
	return real.replace(/[\\/]+$/, "") || real;
}

/**
 * Comparison key for a path (case-folded on Windows, symlink-resolved everywhere).
 * @param p Path to key.
 * @returns Stable deduplication key.
 */
export async function keyOf(p: string): Promise<string> {
	const canonical = await canonicalPath(p);
	return process.platform === "win32" ? canonical.toLowerCase() : canonical;
}

export async function isPaladinsInstallation(gamePath: string): Promise<boolean> {
	const binaries = path.join(gamePath, "Binaries");
	if (!(await exists(binaries))) return false;
	return (
		(await exists(path.join(binaries, "Win64", "Paladins.exe"))) ||
		(await exists(path.join(binaries, "Win32", "Paladins.exe")))
	);
}

/**
 * Lists child directories of `dir`. When `followSymlinks` is true, symlinked directories
 * (common in Steam/Games folders) are included; callers deduplicate via `keyOf`.
 * @param dir Parent directory to read.
 * @param followSymlinks Whether to include symlinks pointing to directories.
 * @returns Full paths of child directories.
 */
export async function subfolders(dir: string, followSymlinks = false): Promise<string[]> {
	try {
		const entries = await fs.promises.readdir(dir, { withFileTypes: true });
		const results: string[] = [];
		for (const entry of entries) {
			const full = path.join(dir, entry.name);
			if (entry.isDirectory()) {
				results.push(full);
			} else if (followSymlinks && entry.isSymbolicLink()) {
				const stat = await fs.promises.stat(full).catch(() => null);
				if (stat?.isDirectory()) results.push(full);
			}
		}
		return results;
	} catch {
		return [];
	}
}

export const PROMISING = /paladins|games?|steam|epic|hi-?rez|tempest|program ?files/i;
export const SKIPPED =
	/^(\$|\.|windows$|system volume information$|recovery$|perflogs$|programdata$|users$|appdata$|node_modules$)/i;
export const SWEEP_DEPTH = 4;

/**
 * Walks promising subdirectories up to `maxDepth`, guarding against symlink loops
 * with a canonical-key `visited` set.
 * @param dir Starting directory.
 * @param depth Current recursion depth.
 * @param deadline Epoch ms deadline after which walking stops.
 * @param visit Visitor returning true when `dir` is a game folder (no need to descend).
 * @param visited Canonical keys already visited in this sweep.
 * @param maxDepth Maximum recursion depth.
 */
export async function sweep(
	dir: string,
	depth: number,
	deadline: number,
	visit: (dir: string) => Promise<boolean>,
	visited: Set<string>,
	maxDepth = SWEEP_DEPTH,
): Promise<void> {
	if (Date.now() > deadline) return;
	const dirKey = await keyOf(dir);
	if (visited.has(dirKey)) return;
	visited.add(dirKey);

	// A game folder holds no other installs.
	if (await visit(dir)) return;
	if (depth >= maxDepth || (depth > 0 && !PROMISING.test(path.basename(dir)))) return;
	const children = (await subfolders(dir, true)).filter(
		(child) => !SKIPPED.test(path.basename(child)),
	);
	await Promise.all(
		children.map((child) => sweep(child, depth + 1, deadline, visit, visited, maxDepth)),
	);
}

/**
 * Creates a symlink-deduplicating collector for discovered Paladins installs.
 * @param known Instance paths already in the library.
 * @param onFound Optional callback invoked when a unique install is added.
 * @returns Helper with `add(candidate, source)` and `values()`.
 */
export async function createInstallCollector(
	known: string[] = [],
	onFound?: (install: FoundInstallation) => void,
): Promise<{
	add: (candidate: string, source: InstallationSource) => Promise<boolean>;
	values: () => FoundInstallation[];
}> {
	const found = new Map<string, FoundInstallation>();
	const knownPaths = new Map<string, string>();

	for (const instancePath of known) {
		const folder = (await resolveGameFolder(instancePath)) ?? instancePath;
		const key = await keyOf(folder);
		knownPaths.set(key, folder);
	}

	const add = async (candidate: string, source: InstallationSource): Promise<boolean> => {
		const real = await canonicalPath(candidate);
		const key = process.platform === "win32" ? real.toLowerCase() : real;
		if (found.has(key)) return true;
		if (!(await isPaladinsInstallation(real))) return false;
		const alreadyKnown = knownPaths.has(key);
		const install: FoundInstallation = {
			path: knownPaths.get(key) ?? real,
			source,
			canonicalPath: real,
			key,
			alreadyKnown,
		};
		found.set(key, install);
		onFound?.(install);
		return true;
	};

	return {
		add,
		values: () => [...found.values()],
	};
}
