import { SvelteMap, SvelteSet } from "svelte/reactivity";
import { m } from "$lib/paraglide/messages";
import { invoke } from "$lib/platform/api";
import { getQueryClient } from "$lib/queries/client";
import type { ModRecord } from "$lib/core/mods";

/** True when the instance uses V3 loading (no unmigrated V2 mods cached). */
export function isV3Instance(gamePath: string): boolean {
	const mods = getQueryClient()?.getQueryData<ModRecord[]>(["mods", gamePath]);
	return !mods?.some((mod) => mod.Kind === "V2" && mod.Loader !== "V3");
}

// Mods being downloaded or installed, listed above the instance's mod list until the real
// entry shows up.
export type PendingInstall = {
	id: string;
	gamePath: string;
	/** Set when the mod may already be installed: its row is locked meanwhile. */
	modId?: string;
	/** Enabling or disabling an installed mod: the work shows in the mod's own row. */
	inPlace?: boolean;
	operation?: "enable" | "disable" | "remove" | "migrate";
	name: string;
	version?: string;
	author?: string;
	/** Download progress 0–1, or patching progress with `patching`; null while installing or
	 * when the size is unknown. */
	progress: number | null;
	/** The CLI rebuilds game files from mod deltas and `progress` follows it. */
	patching?: boolean;
	/** Instance uses V3 runtime loading (game files are not patched on disk). */
	v3?: boolean;
};

/** What a busy row says: download or patching percentage, else its current operation. */
export function pendingStatus(install: PendingInstall): string {
	if (install.progress === null) {
		switch (install.operation) {
			case "enable": {
				return m.mod_row_enabling();
			}
			case "disable": {
				return m.mod_row_disabling();
			}
			case "remove": {
				return m.mod_row_removing();
			}
			case "migrate": {
				return m.mod_row_migrating();
			}
			default: {
				return m.mod_row_installing();
			}
		}
	}
	const percent = Math.round(install.progress * 100);
	if (install.operation === "migrate") {
		return m.mod_row_migrating_progress({ percent });
	}
	if (install.patching) {
		return install.v3 ? m.mod_row_preparing({ percent }) : m.mod_row_patching({ percent });
	}
	return `${percent}%`;
}

export const pendingInstalls = $state<{ value: PendingInstall[] }>({ value: [] });
export const activeModCommands = new SvelteMap<string, number>();
export const modOperationFailures = new SvelteMap<string, number>();

export function recordModOperationFailure(gamePath: string) {
	modOperationFailures.set(gamePath, (modOperationFailures.get(gamePath) ?? 0) + 1);
}

export function beginModCommand(gamePath: string) {
	activeModCommands.set(gamePath, (activeModCommands.get(gamePath) ?? 0) + 1);
	let finished = false;
	return (successful: boolean) => {
		if (finished) return;
		finished = true;
		if (!successful) recordModOperationFailure(gamePath);
		const remaining = (activeModCommands.get(gamePath) ?? 1) - 1;
		if (remaining) activeModCommands.set(gamePath, remaining);
		else activeModCommands.delete(gamePath);
	};
}

/** Ids of mods whose install just finished, so their row fades in. */
export const justInstalled = new SvelteSet<string>();

// Installs finishing close together share list refreshes: one runs per instance at a time (a
// second invalidate would cancel it), and whoever finishes meanwhile waits for the next one.
const refreshes = new Map<string, { running: Promise<unknown>; next?: Promise<unknown> }>();

function refreshModList(gamePath: string): Promise<unknown> {
	const current = refreshes.get(gamePath);
	if (current?.next) return current.next;
	const start = () => {
		const entry = {
			running:
				getQueryClient()?.invalidateQueries(
					{ queryKey: ["mods", gamePath] },
					{ throwOnError: true },
				) ?? Promise.resolve(),
		};
		refreshes.set(gamePath, entry);
		const cleanup = () => {
			if (refreshes.get(gamePath) === entry) refreshes.delete(gamePath);
		};
		void entry.running.then(cleanup, cleanup);
		return entry.running;
	};
	if (!current) return start();
	current.next = current.running.then(start);
	return current.next;
}

// `downloading` starts the row at 0% instead of in the installing state.
export function trackInstall(
	gamePath: string,
	info: Pick<PendingInstall, "name" | "version" | "modId" | "inPlace" | "operation">,
	downloading = false,
) {
	const id = crypto.randomUUID();
	const progress = downloading ? 0 : null;
	let finished = false;
	pendingInstalls.value = [
		...pendingInstalls.value,
		{ id, gamePath, ...info, progress, v3: isV3Instance(gamePath) },
	];
	const patch = (changes: Partial<PendingInstall>) => {
		pendingInstalls.value = pendingInstalls.value.map((p) =>
			p.id === id ? { ...p, ...changes } : p,
		);
	};
	// Empty values never overwrite what the row already shows.
	const setInfo = (info: { name?: string; version?: string; author?: string; modId?: string }) =>
		patch(Object.fromEntries(Object.entries(info).filter(([, v]) => v)));
	return {
		setProgress: (progress: number | null) => patch({ progress }),
		setPatching: (progress: number) => patch({ progress, patching: true }),
		setInfo,
		// Lets the bar ease to full before it gives way to the installing spinner; the install
		// itself does not wait for this.
		downloadDone() {
			patch({ progress: 1 });
			setTimeout(() => patch({ progress: null }), 350);
		},
		// Fills in name, version and authors from the package's manifest once it is on disk,
		// and hands the manifest back (null when the package has none or cannot be read).
		async readPackage(file: string) {
			const manifest = await invoke("mods:read-manifest", { path: file }).catch(() => null);
			if (!manifest) return null;
			setInfo({
				name: manifest.name,
				version: manifest.version,
				author: manifest.authors.join(", "),
				modId: manifest.id,
			});
			return manifest;
		},
		// After a successful install, waits for the refreshed list so the real row replaces the
		// placeholder without a gap, and marks that row (`modId`) to fade in.
		async finish(installed: boolean, modId?: string, successful = installed) {
			if (finished) return;
			finished = true;
			if (!successful) recordModOperationFailure(gamePath);
			try {
				if (installed) {
					await refreshModList(gamePath);
					if (modId) {
						justInstalled.add(modId);
						setTimeout(() => justInstalled.delete(modId), 1000);
					}
				}
			} catch (error) {
				if (successful) recordModOperationFailure(gamePath);
				throw error;
			} finally {
				pendingInstalls.value = pendingInstalls.value.filter((p) => p.id !== id);
			}
		},
	};
}

export type InstallTracker = ReturnType<typeof trackInstall>;
