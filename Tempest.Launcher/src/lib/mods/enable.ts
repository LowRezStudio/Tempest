import { disableMod, enableMod } from "$lib/core/mods";
import { confirmReplaceMod } from "$lib/mods/ui.svelte";
import { getQueryClient } from "$lib/queries/client";
import type { ModInstallResult, ModRecord, PatchProgress } from "$lib/core/mods";

/** The player kept their mods as they were; nothing to report. */
export class ModChangeCancelledError extends Error {
	constructor() {
		super("cancelled");
		this.name = "ModChangeCancelledError";
	}
}

/**
 * Turns a mod on. When it does not work with an enabled one, asks whether to turn that one off.
 * @param gamePath - The instance's game folder.
 * @param modName - The mod to turn on.
 * @param onProgress - Receives the progress of rebuilding game files.
 * @returns The CLI's answer; throws ModChangeCancelledError when the player keeps the other mod.
 */
export async function enableModAsking(
	gamePath: string,
	modName: string,
	onProgress?: PatchProgress,
): Promise<ModInstallResult> {
	const result = await enableMod(gamePath, modName, onProgress);
	if (!result.Conflict || !result.ConflictingMods?.length) return result;
	const others = result.ConflictingMods;
	const enablingMod = getQueryClient()
		?.getQueryData<ModRecord[]>(["mods", gamePath])
		?.find((mod) => mod.Name === modName);
	const choice = await confirmReplaceMod(modName, true, others, result.NewModName, true, false, {
		gamePath,
		newModId: enablingMod?.Id,
		newModVersion: enablingMod?.Version,
		newModAuthor: enablingMod?.Author,
	});
	if (choice !== "replace") throw new ModChangeCancelledError();
	for (const other of others) {
		const off = await disableMod(gamePath, other.ModName);
		if (!off.Success) return off;
	}
	return enableMod(gamePath, modName, onProgress);
}
