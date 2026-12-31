import { beginModCommand } from "$lib/mods/pendingInstalls.svelte";
import { fetch as httpFetch, invoke, listen } from "$lib/platform/api";
import { getQueryClient } from "$lib/queries/client";
import { instanceMap, updateInstance } from "$lib/stores/instance.svelte";
import { appendProcessLogs } from "$lib/stores/processes.svelte";
import { modRepositoryURL } from "$lib/stores/settings.svelte";
import { reportAntivirusBlocks } from "./antivirus.svelte";
import { getAppVersion } from "./appVersion";
import { createCommand } from "./command";
import type { KeybindsConfig, ZipEntry } from "$ipc/contract";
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

// ---- Cooked packages: the host zips, writes and installs them, the renderer
// only forwards its settings and the staged path. ----

// Writes a cooked package to the host's temp dir; the path is what installs use.
export function stageModPack(filename: string, data: Uint8Array): Promise<string> {
	return invoke("mods:stage-pack", { filename, data });
}

// Save dialog + copy of a staged package; null when the user cancels.
export function saveStagedModPack(stagedPath: string): Promise<string | null> {
	return invoke("mods:save-staged-pack", { stagedPath });
}

// Drops a staged package the cooker replaced (an install may still be reading it).
export function discardStagedModPack(stagedPath: string): Promise<void> {
	return invoke("mods:discard-staged-pack", { stagedPath });
}

// Cooks the keybinds settings into a .tempest package staged in the temp dir.
export function cookKeybindsMod(
	name: string,
	version: string,
	config: KeybindsConfig,
): Promise<string> {
	return invoke("keybinds:cook", { name, version, config });
}

// ---- Cooker plumbing: the zip container and UPK compression run host-side ----

// Zips path/payload pairs into a package.
export function buildZipArchive(
	entries: { path: string; data: Uint8Array }[],
): Promise<Uint8Array> {
	return invoke("zip:build", { entries });
}

// Lists a zip archive's files, leaving the package layout to the caller.
export function readZipArchive(data: Uint8Array): Promise<ZipEntry[]> {
	return invoke("zip:read", { data });
}

// Compresses a package the renderer holds as bytes.
export function optimizeUpkData(name: string, data: Uint8Array) {
	return invoke("upk:optimize-data", { name, data });
}

// Compresses a package on disk; only its path crosses the bridge.
export function optimizeUpkFile(path: string) {
	return invoke("upk:optimize", { path });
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

const normalizePath = (p: string) => p.replace(/[\\/]+$/, "").toLowerCase();

const instanceForGamePath = (gamePath: string) => {
	const target = normalizePath(gamePath);
	return Object.values(instanceMap.value).find(
		(i) => i?.path && normalizePath(i.path) === target,
	);
};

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
	if (instanceForGamePath(gamePath)?.modStorageFormat === "v2") args.push("--loader", "v2");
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
			const instance = instanceForGamePath(gamePath);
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

// ---- Mod cooker: signing and repository publishing (via the CLI) ----

type CliResult = { code: number | null; signal: string | null; stdout: string; stderr: string };

export const describeError = (error: unknown): string =>
	error instanceof Error ? error.message : String(error);

const runCli = async (args: string[], label: string): Promise<CliResult> => {
	appendProcessLogs([`Running command: tempest ${args.join(" ")}`], false, "mods");
	const res = await createCommand(args).execute();
	if (res.stdout) appendProcessLogs(res.stdout.split("\n").filter(Boolean), false, "mods");
	if (res.stderr) appendProcessLogs(res.stderr.split("\n").filter(Boolean), true, "mods");
	if (res.code !== 0) {
		const detail = res.stderr.trim() || res.stdout.trim() || `exit ${res.code}`;
		throw new Error(`${label}: ${detail}`);
	}
	return res;
};

// Signs a .tempest package in place with the default signing key; returns the
// signer description ("user id [fingerprint]"). Throws SigningKeyMissingError
// when this machine has no signing key yet — the UI asks for a key name, calls
// generateSigningKey, then signs again.
export class SigningKeyMissingError extends Error {
	constructor(message = "no signing key on this machine") {
		super(message);
		this.name = "SigningKeyMissing";
	}
}

const KEY_MISSING_PATTERN =
	/no signing key|could not find file|no such file|does not exist|not found/i;

// True when generation failed because a signing key is already on this machine.
export const isKeyExistsError = (message: string): boolean => /already exists/i.test(message);

export const signModPackage = async (packagePath: string): Promise<string> => {
	appendProcessLogs([`Running command: tempest mod sign ${packagePath}`], false, "mods");
	const res = await createCommand(["mod", "sign", packagePath]).execute();
	if (res.stdout) appendProcessLogs(res.stdout.split("\n").filter(Boolean), false, "mods");
	if (res.stderr) appendProcessLogs(res.stderr.split("\n").filter(Boolean), true, "mods");
	if (res.code !== 0) {
		const detail = res.stderr.trim() || res.stdout.trim() || `exit ${res.code}`;
		if (KEY_MISSING_PATTERN.test(detail)) throw new SigningKeyMissingError(detail);
		throw new Error(`signing failed: ${detail}`);
	}
	// "Signed '<path>' with <user id> [<fingerprint>]"
	const signer = /^Signed '.*' with (.+)$/m.exec(res.stdout)?.[1]?.trim();
	return signer ?? "";
};

// Generates the default signing key with the user-chosen identity, trusted on
// this machine; `mod sign` picks it up afterwards.
export const generateSigningKey = async (id: string): Promise<void> => {
	await runCli(["mod", "gen-key", "--id", id], "signing key generation failed");
};

// Signs arbitrary text with the default signing key (the CLI's `mod sign-text`)
// and returns the armored PGP signature. Used to prove key ownership: paste the
// signature on your account page of the mod repository.
export const signText = async (text: string): Promise<string> => {
	const res = await runCli(["mod", "sign-text", text], "signing failed");
	return res.stdout.trim();
};

export type RepoPublishListing = {
	patches: string[];
	rangeFrom?: string;
	rangeTo?: string;
	summary: string;
	tags: string;
	changelog?: string;
	repository?: string;
	/** How generative AI was used, null for not at all; unset keeps what the mod says now. */
	aiDisclosure?: string | null;
};

export type RepoPublishResult = {
	state: string;
	modId?: string;
	version?: string;
	errors: string[];
	warnings: string[];
};

// Publishes a signed .tempest package to the configured mod repository.
export const repoPublish = async (
	packagePath: string,
	listing: RepoPublishListing,
): Promise<RepoPublishResult> => {
	const args = ["mod", "publish", packagePath];
	for (const patch of listing.patches) args.push("--patch", patch);
	if (listing.rangeFrom) args.push("--from", listing.rangeFrom);
	if (listing.rangeTo) args.push("--to", listing.rangeTo);
	if (listing.summary) args.push("--summary", listing.summary);
	if (listing.tags) args.push("--tags", listing.tags);
	if (listing.changelog) args.push("--changelog", listing.changelog);
	if (listing.repository) args.push("--repository", listing.repository);
	if (listing.aiDisclosure) args.push("--ai-disclosure", listing.aiDisclosure);
	else if (listing.aiDisclosure === null) args.push("--no-ai-disclosure");
	args.push("--json");

	appendProcessLogs([`Running command: tempest mod publish ${packagePath}`], false, "mods");
	// Publish against the repository the launcher browses, not just the CLI's own config.
	const res = await createCommand(args, { TEMPEST_REPO_URL: modRepositoryURL.value }).execute();
	if (res.stdout) appendProcessLogs(res.stdout.split("\n").filter(Boolean), false, "mods");
	if (res.stderr) appendProcessLogs(res.stderr.split("\n").filter(Boolean), true, "mods");

	const parse = (): RepoPublishResult | null => {
		try {
			const intent = JSON.parse(res.stdout.trim()) as {
				state?: string;
				result?: {
					modId?: string;
					version?: string;
					errors?: string[];
					warnings?: string[];
				};
			};
			if (!intent.state) return null;
			return {
				state: intent.state,
				modId: intent.result?.modId,
				version: intent.result?.version,
				errors: intent.result?.errors ?? [],
				warnings: intent.result?.warnings ?? [],
			};
		} catch {
			return null;
		}
	};

	if (res.code === 0) return parse() ?? { state: "done", errors: [], warnings: [] };
	// A "failed" inspection still prints its intent JSON; other failures only stderr.
	const failed = parse();
	if (failed) return failed;
	throw new Error(res.stderr.trim() || res.stdout.trim() || `exit ${res.code}`);
};

// Stores an API key for the mod repository (same repo.json the CLI uses).
// Throws when the repository rejects the key.
export const repoLogin = async (apiKey: string): Promise<string> => {
	const res = await createCommand(["mod", "login", apiKey], {
		TEMPEST_REPO_URL: modRepositoryURL.value,
	}).execute();
	if (res.stdout) appendProcessLogs(res.stdout.split("\n").filter(Boolean), false, "mods");
	if (res.code !== 0) throw new Error(res.stderr.trim() || `exit ${res.code}`);
	return res.stdout.trim();
};

// True when the repository rejected the credentials (needs the sign-in form,
// not a generic error).
export const isRepoAuthError = (message: string): boolean =>
	/no api key|unauthorized|401|403/i.test(message);
