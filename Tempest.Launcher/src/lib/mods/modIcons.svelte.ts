import { getQueryClient } from "$lib/queries/client";
import { createInstalledIconsQuery } from "$lib/queries/mods";
import { createRepoModsQuery } from "$lib/queries/repo";
import type { ModRecord } from "$lib/core/mods";

/**
 * Looks up icons and authors for a set of mod IDs across the repository cache and an instance's
 * installed V2/V3 mod folders.
 * @param gamePath Reactive instance game folder (empty string when unknown).
 * @param modIds Reactive list of mod IDs to inspect.
 * @param enabled Optional reactive flag to pause queries while a dialog is closed.
 * @returns Helpers returning the best available icon URL and author name for a mod ID.
 */
export function createModMetaLookup(
	gamePath: () => string,
	modIds: () => string[],
	enabled: () => boolean = () => true,
) {
	const activeIds = () => (enabled() ? [...new Set(modIds().filter(Boolean))] : []);
	const installedMods = () => {
		const path = gamePath();
		if (!path) return [] as ModRecord[];
		return getQueryClient()?.getQueryData<ModRecord[]>(["mods", path]) ?? [];
	};
	const storePaths = () =>
		Object.fromEntries(
			installedMods()
				.filter((mod) => mod.Kind === "V2" && mod.StorePath)
				.map((mod) => [mod.Id, mod.StorePath]),
		);

	const repoMods = createRepoModsQuery(activeIds);
	const localIcons = createInstalledIconsQuery(
		() => (enabled() ? gamePath() : ""),
		activeIds,
		storePaths,
	);

	function iconOf(id: string | undefined, explicit?: string | null): string | null {
		if (explicit) return explicit;
		if (!id) return null;
		return repoMods.data?.get(id)?.icon ?? localIcons.data?.get(id) ?? null;
	}

	function authorOf(id: string | undefined, explicit?: string | null): string | undefined {
		if (explicit) return explicit;
		if (!id) return undefined;
		const repoAuthor = repoMods.data?.get(id)?.owner.displayName;
		if (repoAuthor) return repoAuthor;
		const local = installedMods().find((mod) => mod.Id === id);
		return local?.Author;
	}

	return {
		iconOf,
		authorOf,
	};
}
