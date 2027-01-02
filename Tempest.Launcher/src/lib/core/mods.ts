import { beginModCommand } from "$lib/mods/pendingInstalls.svelte";
import { fetch as httpFetch, invoke, listen } from "$lib/platform/api";
import { getQueryClient } from "$lib/queries/client";
import { instanceAt, updateInstance } from "$lib/stores/instance.svelte";
import { appendProcessLogs } from "$lib/stores/processes.svelte";
import { reportAntivirusBlocks } from "./antivirus.svelte";
import { getAppVersion } from "./appVersion";
import { createCommand } from "./command";
import type { Instance } from "$lib/types/instance";

const LATEST_CORE_API = "https://api.github.com/repos/LowRezStudio/TgMod/releases/latest";
const CORE_VERSION_KEY = "tempest_core_remote_version";

export async function downloadRemoteMod(
	url: string,
	filename: string,
	onProgress?: (received: number, total: number | null) => void,
	cache?: { modId: string; version: string; sha256?: string },
): Promise<string> {
	// Host-side download: the bytes stream straight to a temp file in the main
	// process (no renderer memory, no CORS) and we only pass the path around.
	if (!onProgress) return invoke("mods:download-to-temp", { url, filename, cache });
	const progressId = crypto.randomUUID();
	const unlisten = await listen("mods:download-progress", ({ id, received, total }) => {
		if (id === progressId) onProgress(received, total);
	});
	try {
		return await invoke("mods:download-to-temp", { url, filename, progressId, cache });
	} finally {
		unlisten();
	}
}

export type ModAuthor = {
	Name: string;
	Link: string;
	Avatar?: string;
};

/** One `[mod].dependencies` entry as the CLI records it; the id "tempest" is the launcher itself. */
export type ModDependency = {
	Id: string;
	/** As written after the id (">=1.0.0"); empty means any version. */
	Requirement: string;
};

export type ModRecord = {
	Id: string;
	Name: string;
	Author: string;
	Authors?: ModAuthor[];
	Version: string;
	Enabled: boolean;
	Kind: string;
	OriginalPath: string;
	InstalledFiles: string[];
	OwnedFiles: string[];
	/** Game files this mod changes through package deltas. */
	DeltaFiles?: string[];
	/** Lua source files bundled with this installed mod, relative to its mod directory. */
	LuaFiles?: string[];
	Readme?: string;
	ReadmeContent?: string;
	/** From the manifest at install time; absent on records older than dependencies. */
	Dependencies?: ModDependency[];
	/** SHA-256 of the installed package; empty or absent on records older than the field. */
	PackageHash?: string;
	/** "client", "server" or "both"; empty when the manifest does not say. */
	Side?: string;
	Incompatible?: ModDependency[];
	Deprecated?: { Replacement: string; Reason: string } | null;
	/** Explicit V3 load order (0 = top of list / highest priority). */
	LoadOrder?: number;
	/** Loader mode: "V3" for runtime redirection via .tempest/v3/, empty/absent for V1/V2. */
	Loader?: string;
	/** Content-addressed key inside the shared mod store (<modId>/<hash16>). */
	StoreKey?: string;
	/** Resolved absolute path to the mod's shared store directory. */
	StorePath?: string;
};

export type ModMigrationResult = {
	Success: boolean;
	Message: string;
	MigratedCount: number;
	ReusedFromStoreCount: number;
	RestoredFiles: number;
	ManifestFiles: number;
	Warnings: string[];
};

export type ModConflictInfo = {
	ModId: string;
	ModName: string;
	ModVersion?: string;
	ConflictingFiles: string[];
	/** One of the two says it does not work with the other; no files need to overlap. */
	Incompatible?: boolean;
};

export type ModInstallResult = {
	Success: boolean;
	Message: string;
	Mod?: ModRecord;
	Conflict?: boolean;
	IsModConflict?: boolean;
	/** True when both mods can stay installed by choosing load priority (--priority above|below). */
	SupportsPriority?: boolean;
	/** Code signed by a key that is not trusted; install again with allowUntrusted once the user agrees. */
	Unverified?: boolean;
	/** Who signed an Unverified mod, "user id [fingerprint]". */
	Signer?: string;
	/** The published key lists could not be reached, so only the built-in keys were trusted. */
	KeyListOffline?: boolean;
	ConflictingMods?: ModConflictInfo[];
	NewModName?: string;
	/** Installed, but these dependencies are not installed and enabled at a fitting version. */
	MissingDependencies?: ModDependency[];
	/** Refused: the package needs this Tempest version and the launcher is older. */
	TempestRequired?: string;
	/** Refused before anything was written: files it would replace are held open, most likely
	 * by the running game. The launcher queues the install for when the game has closed. */
	FilesInUse?: boolean;
	/** The files of a FilesInUse refusal, relative to the game folder. */
	LockedFiles?: string[];
	/** `defer`: every check passed but nothing was written (queued while the game runs). */
	Deferred?: boolean;
	/** A `Deferred` mod that is only Lua scripts: it can install now and reload in the game. */
	HotReloadable?: boolean;
};

export type ModListResult = {
	Mods: ModRecord[];
};

export type ModReorderResult = {
	Success: boolean;
	Message: string;
	Mods: ModRecord[];
};

/** Game versions that receive automatic Tempest Core updates. */
const CORE_MOD_VERSIONS = new Set(["0.56", "0.57"]);

export const checkForCoreUpdatesAndInstall = async (instances: Instance[]): Promise<void> => {
	try {
		const res = await httpFetch(LATEST_CORE_API, {
			method: "GET",
			headers: { Accept: "application/vnd.github+json" },
		});
		if (!res.ok) return;
		const data = await res.json();
		const tag: string = data.tag_name;
		if (!tag) return;
		const stored = localStorage.getItem(CORE_VERSION_KEY);
		if (stored === tag) return;
		const asset =
			(data.assets as Array<{ name: string; browser_download_url: string }>)?.find(
				(a) => a.name === "Tempest.Core.Tempest",
			) ??
			(data.assets as Array<{ name: string; browser_download_url: string }>)?.find(
				(a) => a.name === "Tempest Core.tempest",
			) ??
			(data.assets as Array<{ name: string; browser_download_url: string }>)?.[0];
		if (!asset?.browser_download_url) return;
		appendProcessLogs([`New Tempest Core ${tag} found, downloading...`], false, "mods");
		const modFile = await downloadRemoteMod(asset.browser_download_url, "Tempest.Core.Tempest");
		const coreInstances = instances.filter(
			(instance) => instance.version && CORE_MOD_VERSIONS.has(instance.version),
		);
		if (coreInstances.length === 0) {
			localStorage.setItem(CORE_VERSION_KEY, tag);
			return;
		}
		for (const instance of coreInstances) {
			try {
				appendProcessLogs(
					[`Updating ${instance.label} (${instance.version}) to Core ${tag}`],
					false,
					"mods",
				);
				await installMod(instance.path, modFile, true);
			} catch (error) {
				console.error(`Failed to update ${instance.label}:`, error);
			}
		}
		localStorage.setItem(CORE_VERSION_KEY, tag);
		appendProcessLogs(
			[`Tempest Core updated to ${tag} for ${coreInstances.length} instance(s)`],
			false,
			"mods",
		);
		for (const instance of coreInstances) {
			void getQueryClient()?.invalidateQueries({ queryKey: ["mods", instance.path] });
		}
	} catch (error) {
		console.error("Core update check failed:", error);
	}
};

export const listMods = async (gamePath: string): Promise<ModRecord[]> => {
	const args = ["mod", "list", gamePath, "--json"];
	appendProcessLogs([`Running command: tempest ${args.join(" ")}`], false, "mods");
	const res = await createCommand(args).execute();

	if (res.stdout) {
		appendProcessLogs(res.stdout.split("\n").filter(Boolean), false, "mods");
	}
	if (res.stderr) {
		appendProcessLogs(res.stderr.split("\n").filter(Boolean), true, "mods");
	}

	if (res.code !== 0) throw new Error(res.stderr.trim() || "Could not read installed mods");
	try {
		const parsed = JSON.parse(res.stdout) as ModListResult;
		return parsed.Mods || [];
	} catch (error) {
		console.error("Failed to parse mods list:", error);
		throw error;
	}
};

/** Fraction 0–1 of the game files the CLI is rebuilding from mod deltas. */
export type PatchProgress = (fraction: number) => void;

// `[progress] 42% Applying changes to X.upk (2/5)` on stderr while game files are rebuilt.
const PROGRESS_LINE = /^\[progress\] (\d+(?:\.\d+)?)%/;

// V2 reports locked files explicitly; legacy installers report the OS sharing error.
const IN_USE_PATTERN = /being used by another process|sharing violation|\bEBUSY\b|busy or locked/i;
export const modFilesInUse = (res: ModInstallResult) =>
	!!res.FilesInUse || IN_USE_PATTERN.test(res.Message);

// Runs a mod command that answers a ModInstallResult and logs its output, progress lines left out.
async function runModCommand(
	args: string[],
	what: string,
	onProgress?: PatchProgress,
): Promise<ModInstallResult> {
	const finish = beginModCommand(args[2]);
	let successful = false;
	try {
		if (args[1] === "install") {
			// Check the package's launcher requirement while keeping the install marked busy.
			const appVersion = await getAppVersion().catch(() => undefined);
			if (appVersion) args.push("--tempest-version", appVersion);
		}
		const result = await executeModCommand(args, what, onProgress);
		successful =
			result.Success ||
			result.Unverified === true ||
			result.Conflict === true ||
			result.Deferred === true ||
			modFilesInUse(result);
		return result;
	} finally {
		finish(successful);
	}
}

async function executeModCommand(
	args: string[],
	what: string,
	onProgress?: PatchProgress,
): Promise<ModInstallResult> {
	appendProcessLogs([`Running command: tempest ${args.join(" ")}`], false, "mods");
	let partial = "";
	const res = await createCommand(args).execute(
		onProgress &&
			((data) => {
				const lines = (partial + data).split("\n");
				partial = lines.pop() ?? "";
				for (const line of lines) {
					const match = PROGRESS_LINE.exec(line.trim());
					if (match) onProgress(Number(match[1]) / 100);
				}
			}),
	);

	if (res.stdout) {
		appendProcessLogs(res.stdout.split("\n").filter(Boolean), false, "mods");
	}
	const stderr = res.stderr
		.split("\n")
		.filter((line) => line && !PROGRESS_LINE.test(line.trim()));
	if (stderr.length) {
		appendProcessLogs(stderr, true, "mods");
	}

	try {
		return JSON.parse(res.stdout) as ModInstallResult;
	} catch (error) {
		console.error(`Failed to parse ${what} result:`, error, res.stdout, res.stderr);
		return { Success: false, Message: "Internal error parsing CLI output" };
	}
}

export const installMod = (
	gamePath: string,
	modFile: string,
	replace = false,
	allowUntrusted = false,
	/** Run every check, then stop before writing (Deferred): the game is running. */
	defer = false,
	onProgress?: PatchProgress,
	priority?: "above" | "below",
): Promise<ModInstallResult> => {
	const args = ["mod", "install", gamePath, modFile];
	if (instanceAt(gamePath)?.modStorageFormat === "v2") args.push("--loader", "v2");
	if (replace) args.push("--replace");
	if (priority) args.push("--priority", priority);
	if (defer) args.push("--defer");
	if (allowUntrusted) args.push("--allow-untrusted");
	args.push("--json");
	return runModCommand(args, "install mod", onProgress);
};

export const reorderMods = async (
	gamePath: string,
	modIds: string[],
	onProgress?: PatchProgress,
): Promise<ModReorderResult> => {
	const finish = beginModCommand(gamePath);
	let successful = false;
	try {
		const args = ["mod", "reorder", gamePath, modIds.join(","), "--json"];
		appendProcessLogs([`Running command: tempest ${args.join(" ")}`], false, "mods");
		let partial = "";
		const res = await createCommand(args).execute(
			onProgress &&
				((data) => {
					const lines = (partial + data).split("\n");
					partial = lines.pop() ?? "";
					for (const line of lines) {
						const match = PROGRESS_LINE.exec(line.trim());
						if (match) onProgress(Number(match[1]) / 100);
					}
				}),
		);
		if (res.stdout) appendProcessLogs(res.stdout.split("\n").filter(Boolean), false, "mods");
		const stderr = res.stderr
			.split("\n")
			.filter((line) => line && !PROGRESS_LINE.test(line.trim()));
		if (stderr.length) appendProcessLogs(stderr, true, "mods");
		try {
			const parsed = JSON.parse(res.stdout) as ModReorderResult;
			successful = parsed.Success;
			return parsed;
		} catch (error) {
			console.error("Failed to parse reorder result:", error, res.stdout, res.stderr);
			return { Success: false, Message: "Internal error parsing CLI output", Mods: [] };
		}
	} finally {
		finish(successful);
	}
};

export const removeMod = (gamePath: string, modName: string, onProgress?: PatchProgress) =>
	runModCommand(["mod", "remove", gamePath, modName, "--json"], "remove mod", onProgress);

export const enableMod = (gamePath: string, modName: string, onProgress?: PatchProgress) =>
	runModCommand(["mod", "enable", gamePath, modName, "--json"], "enable mod", onProgress);

export const disableMod = (gamePath: string, modName: string, onProgress?: PatchProgress) =>
	runModCommand(["mod", "disable", gamePath, modName, "--json"], "disable mod", onProgress);

/** Moves an instance's mods to V3 runtime loading, or back to V2, which patches the game's files. */
export const migrateMods = async (
	gamePath: string,
	to: "v2" | "v3",
	onProgress?: PatchProgress,
): Promise<ModMigrationResult> => {
	const finish = beginModCommand(gamePath);
	let successful = false;
	try {
		const args = ["mod", "migrate", gamePath, "--to", to, "--json"];
		appendProcessLogs([`Running command: tempest ${args.join(" ")}`], false, "mods");
		let partial = "";
		const res = await createCommand(args).execute(
			onProgress &&
				((data) => {
					const lines = (partial + data).split("\n");
					partial = lines.pop() ?? "";
					for (const line of lines) {
						const match = PROGRESS_LINE.exec(line.trim());
						if (match) onProgress(Number(match[1]) / 100);
					}
				}),
		);
		if (res.stdout) appendProcessLogs(res.stdout.split("\n").filter(Boolean), false, "mods");
		const stderr = res.stderr
			.split("\n")
			.filter((line) => line && !PROGRESS_LINE.test(line.trim()));
		if (stderr.length) appendProcessLogs(stderr, true, "mods");
		try {
			const parsed = JSON.parse(res.stdout) as ModMigrationResult;
			successful = parsed.Success;
			// Later installs follow the instance's format, so it has to move along with its mods.
			const instance = instanceAt(gamePath);
			if (successful && instance) updateInstance(instance.id, { modStorageFormat: to });
			return parsed;
		} catch (error) {
			console.error("Failed to parse migrate result:", error, res.stdout, res.stderr);
			return {
				Success: false,
				Message: "Internal error parsing CLI output",
				MigratedCount: 0,
				ReusedFromStoreCount: 0,
				RestoredFiles: 0,
				ManifestFiles: 0,
				Warnings: [],
			};
		}
	} finally {
		finish(successful);
	}
};

export const reloadModDll = async (gamePath: string, modId: string): Promise<ModInstallResult> => {
	const args = ["mod", "reload-dll", gamePath, modId, "--json"];
	appendProcessLogs([`Running command: tempest ${args.join(" ")}`], false, "mods");
	const res = await createCommand(args).execute();
	reportAntivirusBlocks(res.stderr);

	if (res.stdout) {
		appendProcessLogs(res.stdout.split("\n").filter(Boolean), false, "mods");
	}
	if (res.stderr) {
		appendProcessLogs(res.stderr.split("\n").filter(Boolean), true, "mods");
	}

	try {
		return JSON.parse(res.stdout) as ModInstallResult;
	} catch (error) {
		console.error("Failed to parse reload-dll mod result:", error, res.stdout, res.stderr);
		return { Success: false, Message: "Internal error parsing CLI output" };
	}
};

export async function openModFolder(gamePath: string, mod: ModRecord): Promise<void> {
	await invoke("mods:open-location", {
		gamePath,
		mod:
			mod.Kind === "V2"
				? { kind: "V2", modId: mod.Id, storePath: mod.StorePath }
				: {
						kind: "V1",
						targetPath: mod.InstalledFiles?.[0] || mod.OriginalPath || gamePath,
					},
	});
}

export const describeError = (error: unknown): string =>
	error instanceof Error ? error.message : String(error);
