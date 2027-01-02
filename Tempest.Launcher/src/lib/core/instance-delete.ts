import { markInstancePathDismissed } from "$lib/core/auto-import.svelte";
import { removeDuplicate } from "$lib/core/instance-duplicate";
import { listMods, removeMod } from "$lib/core/mods";
import { invoke } from "$lib/platform/api";
import { restoreQueue } from "$lib/rigby/restore-queue";
import { instancesSharing, removeInstance } from "$lib/stores/instance.svelte";
import { gameFolderOf, isAddedInstance } from "$lib/utils/gameFolder";
import type { Instance } from "$lib/types/instance";

export type DeleteMode = "library" | "library_mods" | "delete";

/**
 * @deprecated use DeleteMode
 * @param instance Instance to delete.
 * @param deleteDataOrMode Legacy boolean or the delete mode.
 */
export async function deleteInstance(
	instance: Instance,
	deleteDataOrMode: boolean | DeleteMode,
): Promise<void> {
	const mode: DeleteMode =
		typeof deleteDataOrMode === "boolean"
			? deleteDataOrMode
				? "delete"
				: "library"
			: deleteDataOrMode;

	const isActive = instance.state.type === "downloading" || instance.state.type === "paused";

	// The other instances of the folder still want its download.
	if (isActive && instance.path && instancesSharing(instance.path).length === 1) {
		// Await so the restore process is actually killed before we delete files.
		await restoreQueue.cancel(gameFolderOf(instance.path));
	}

	if (mode === "library_mods" && isAddedInstance(instance.path)) {
		try {
			await removeDuplicate(instance);
		} catch (error) {
			console.error("Failed to delete the instance's folder:", error);
		}
	} else if (mode === "library_mods" && instance.path) {
		try {
			const mods = await listMods(instance.path);
			for (const mod of mods) {
				try {
					await removeMod(instance.path, mod.Name);
				} catch (error) {
					console.error(`Failed to remove mod ${mod.Name}:`, error);
				}
			}
		} catch (error) {
			console.error("Failed to list mods for removal:", error);
		}
	}

	if (mode === "delete" && instance.path) {
		try {
			await invoke("instance:delete-data", { instancePath: gameFolderOf(instance.path) });
		} catch (error) {
			console.error("Failed to delete instance data:", error);
		}
	}

	const isLastForFolder = !!instance.path && instancesSharing(instance.path).length <= 1;

	removeInstance(instance.id);

	if (isLastForFolder && instance.path) {
		void markInstancePathDismissed(instance.path);
	}
}
