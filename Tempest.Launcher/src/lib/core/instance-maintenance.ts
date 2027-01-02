import { RIGBY_BASE_URL, RIGBY_MANIFEST_URL_TEMPLATE } from "$lib/rigby/constants";
import { restoreQueue } from "$lib/rigby/restore-queue";
import { instancesSharing, updateInstance } from "$lib/stores/instance.svelte";
import { gameFolderOf } from "$lib/utils/gameFolder";
import { patchOf } from "$lib/utils/versions";
import type { Instance } from "$lib/types/instance";

/**
 * The download manifest the instance's files are checked against.
 * @param instance - The instance.
 * @returns Its manifest id, or undefined when neither the instance nor its patch has one.
 */
export const manifestIdOf = (instance: Instance): string | undefined =>
	instance.manifestId ?? patchOf(instance.version)?.id;

/**
 * Queues a download that checks the instance's files against its patch and fetches what is
 * missing or damaged.
 * @param instance - The instance to verify.
 * @returns Whether it was queued; it needs a folder and a known manifest.
 */
export function verifyFiles(instance: Instance): boolean {
	const manifestId = manifestIdOf(instance);
	if (!instance.path || !manifestId) return false;
	restoreQueue.add({
		manifests: [RIGBY_MANIFEST_URL_TEMPLATE.replace("{id}", manifestId)],
		outDir: gameFolderOf(instance.path),
		baseUrl: RIGBY_BASE_URL,
		repair: true,
		keepMods: instance.modStorageFormat !== "v2",
	});
	for (const { id } of instancesSharing(instance.path)) {
		updateInstance(id, { state: { type: "downloading" } });
	}
	return true;
}
