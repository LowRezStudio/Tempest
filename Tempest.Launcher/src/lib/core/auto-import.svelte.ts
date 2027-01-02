// Automatic, symlink-safe discovery and import of existing Paladins installations.
// Runs in the background on startup and on demand from Settings > General.
import {
	authFor,
	findExistingInstance,
	loginOf,
	newInstance,
} from "$lib/components/library/folder-import.svelte";
import { addDuplicate, listDuplicates } from "$lib/core/instance-duplicate";
import versions from "$lib/data/versions.json";
import { m } from "$lib/paraglide/messages";
import { invoke } from "$lib/platform/api";
import { findPaladinsInstallations } from "$lib/platforms/discovery";
import { buildQueryOptions } from "$lib/queries/core";
import { addInstance, freeLabel, instanceMap } from "$lib/stores/instance.svelte";
import { DEFAULT_RIFT_SERVER_ID } from "$lib/stores/login-servers.svelte";
import { persistedJSON } from "$lib/stores/persisted.svelte";
import { defaultInstancePath } from "$lib/stores/settings.svelte";
import { addToast } from "$lib/stores/ui.svelte";
import { gameFolderOf } from "$lib/utils/gameFolder";
import type { CanonicalPathEntry } from "$ipc/contract";
import type { Instance } from "$lib/types/instance";
import type { QueryClient } from "@tanstack/svelte-query";

/** Canonical path keys explicitly removed by the user so auto-import skips them next launch. */
export const dismissedAutoImportKeys = persistedJSON<string[]>("dismissedAutoImportKeys", []);

export const autoImportState = $state({
	scanning: false,
	importedCount: 0,
	lastError: "",
});

async function canonicalKeyOf(rawPath: string): Promise<string> {
	const folder = gameFolderOf(rawPath);
	try {
		const map = await invoke("platforms:canonicalize", { paths: [folder] });
		return map[folder]?.key ?? folder.toLowerCase();
	} catch {
		return folder.replaceAll("\\", "/").replace(/\/+$/, "").toLowerCase();
	}
}

export async function markInstancePathDismissed(instancePath: string): Promise<void> {
	const key = await canonicalKeyOf(instancePath);
	if (!dismissedAutoImportKeys.value.includes(key)) {
		dismissedAutoImportKeys.value = [...dismissedAutoImportKeys.value, key];
	}
}

export async function unmarkInstancePathDismissed(instancePath: string): Promise<void> {
	const key = await canonicalKeyOf(instancePath);
	if (dismissedAutoImportKeys.value.includes(key)) {
		dismissedAutoImportKeys.value = dismissedAutoImportKeys.value.filter((k) => k !== key);
	}
}

async function discoverDuplicates(instance: Instance): Promise<void> {
	for (const duplicatePath of await listDuplicates(instance.path)) {
		if (findExistingInstance(duplicatePath)) continue;
		addDuplicate(
			instanceMap.value[instance.id] ?? instance,
			freeLabel(instance.label),
			duplicatePath,
		);
	}
}

/**
 * Scans known launcher directories and drives for Paladins installations,
 * resolving symlinks so duplicates are never created, and imports new matches.
 * @param queryClient Query client used to identify discovered game builds.
 * @param options Scan options (`includeDismissed` re-imports previously removed folders).
 * @returns Number of newly imported installations.
 */
export async function autoImportInstances(
	queryClient: QueryClient,
	options: { includeDismissed?: boolean } = {},
): Promise<number> {
	if (autoImportState.scanning) return 0;

	autoImportState.scanning = true;
	autoImportState.lastError = "";
	autoImportState.importedCount = 0;

	let imported = 0;
	const duplicateTasks: Promise<void>[] = [];

	try {
		const existingInstances = Object.values(instanceMap.value).filter(
			(i): i is Instance => !!i?.path,
		);
		const existingPaths = existingInstances.map((i) => i.path);
		const existingCanonical: Record<string, CanonicalPathEntry> =
			existingPaths.length > 0
				? await invoke("platforms:canonicalize", { paths: existingPaths }).catch(() => ({}))
				: {};

		const skipKeys = new Set<string>();
		for (const entry of Object.values(existingCanonical)) {
			skipKeys.add(entry.key);
		}
		if (!options.includeDismissed) {
			for (const key of dismissedAutoImportKeys.value) {
				skipKeys.add(key);
			}
		}

		const baseDir =
			defaultInstancePath.value ??
			(await invoke("app:default-instance-path").catch(() => ""));
		const folders = baseDir ? [baseDir] : [];

		const seenThisRun = new Set<string>();
		const installs = await findPaladinsInstallations(folders, true, undefined, existingPaths);

		for (const install of installs) {
			if (install.alreadyKnown) continue;
			if (skipKeys.has(install.key) || seenThisRun.has(install.key)) continue;
			seenThisRun.add(install.key);

			let info;
			try {
				info = await queryClient.fetchQuery(buildQueryOptions(install.canonicalPath));
			} catch (error) {
				console.warn("[auto-import] Could not inspect", install.canonicalPath, error);
				continue;
			}
			if (!info?.Id) continue;

			const patch = versions.find((v) => v.id === info.Id);
			if (!patch) continue;

			if (options.includeDismissed && dismissedAutoImportKeys.value.includes(install.key)) {
				dismissedAutoImportKeys.value = dismissedAutoImportKeys.value.filter(
					(k) => k !== install.key,
				);
			}

			const instance = newInstance(
				{
					label: freeLabel(patch.name),
					version: patch.version,
					manifestId: patch.id,
					appId: patch.appId ?? 444090,
					path: install.canonicalPath,
					state: { type: "prepared" },
				},
				authFor(patch.version, loginOf(install.source)),
				patch.version === "8.1" && install.source !== "steam"
					? DEFAULT_RIFT_SERVER_ID
					: undefined,
			);

			addInstance(instance);
			imported += 1;
			autoImportState.importedCount = imported;
			duplicateTasks.push(discoverDuplicates(instance));
		}

		await Promise.allSettled(duplicateTasks);

		if (imported > 0) {
			addToast({
				title: m.auto_import_toast_title(),
				message: m.auto_import_toast_message({ count: imported }),
				tone: "success",
			});
		}
	} catch (error) {
		console.error("[auto-import] Scan failed:", error);
		autoImportState.lastError = error instanceof Error ? error.message : String(error);
	} finally {
		autoImportState.scanning = false;
	}

	return imported;
}
