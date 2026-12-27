import { disableMod, enableMod, listMods, removeMod } from "$lib/core/mods";
import { dependantsOf, newestVersion, patchOf } from "$lib/mods/dependencies";
import { installFromRepo } from "$lib/mods/repoInstall";
import { m } from "$lib/paraglide/messages";
import { getQueryClient } from "$lib/queries/client";
import { fetchRepoVersions } from "$lib/queries/repo";
import { addToast } from "$lib/stores/ui.svelte";
import type { ModInstallResult, ModRecord } from "$lib/core/mods";
import type { RepoMod } from "$lib/queries/repo";

export type Deprecation = { replacement: string | null; reason: string | null };

// The repository's word on a mod counts more than the installed package's, which can be older.
export function deprecationOf(mod: ModRecord | undefined, repo?: RepoMod): Deprecation | null {
	if (repo?.deprecated !== undefined) return repo.deprecated;
	const own = mod?.Deprecated;
	return own ? { replacement: own.Replacement || null, reason: own.Reason || null } : null;
}

export const describeDeprecation = ({ replacement, reason }: Deprecation) =>
	[replacement ? m.mod_deprecated_use({ id: replacement }) : m.mod_deprecated_hint(), reason]
		.filter(Boolean)
		.join(" ");

function check(result: ModInstallResult) {
	if (!result.Success) throw new Error(result.Message);
}

/**
 * Installs the replacement of a deprecated mod, then removes the deprecated one. When the
 * replacement does not install, the old mod is back as it was.
 * @param gamePath - The instance's game folder.
 * @param mod - The deprecated mod.
 * @param replacement - The id of the mod to use instead.
 */
export async function switchToReplacement(
	gamePath: string,
	mod: ModRecord,
	replacement: string,
): Promise<void> {
	let turnedOff = false;
	try {
		const installed = await listMods(gamePath);
		const dependants = dependantsOf(mod.Id, installed);
		if (dependants.length > 0) {
			throw new Error(
				m.mod_replacement_needed({ names: dependants.map((d) => d.Name).join(", ") }),
			);
		}
		const have = installed.find((item) => item.Id.toLowerCase() === replacement.toLowerCase());
		const version = have
			? undefined
			: newestVersion(await fetchRepoVersions(replacement), patchOf(gamePath));
		if (!have && !version) {
			throw new Error(m.mod_replacement_unavailable({ id: replacement }));
		}
		// Off first: both mods usually change the same files.
		if (mod.Enabled) {
			check(await disableMod(gamePath, mod.Name));
			turnedOff = true;
		}
		if (have) {
			if (!have.Enabled) check(await enableMod(gamePath, have.Name));
		} else if (version) {
			const outcome = await installFromRepo(
				gamePath,
				replacement,
				version.version,
				replacement,
				{ sha256: version.sha256 },
			);
			if (outcome.status !== "installed") {
				if (turnedOff) check(await enableMod(gamePath, mod.Name));
				return;
			}
		}
		turnedOff = false;
		check(await removeMod(gamePath, mod.Name));
	} catch (error) {
		if (turnedOff) await enableMod(gamePath, mod.Name).catch(() => {});
		addToast({
			title: mod.Name,
			message: error instanceof Error ? error.message : String(error),
			tone: "error",
		});
	} finally {
		void getQueryClient()?.invalidateQueries({ queryKey: ["mods", gamePath] });
	}
}
