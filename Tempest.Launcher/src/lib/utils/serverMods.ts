import { satisfies } from "./deps.ts";
import type { ServerMod } from "$ipc/contract";
import type { ModRecord } from "$lib/core/mods";
import type { Dependency } from "$lib/utils/deps";

/** One change to an instance's mods before it can join a server. */
export type ServerModStep = {
	action: "install" | "update" | "enable" | "disable" | "remove";
	id: string;
	name: string;
	/** The version the server needs, or the installed one of a mod to turn off. */
	version: string;
	sha256?: string;
	/** For `update`: what is replaced, which can be the same version of another build. */
	installedVersion?: string;
	/** For `disable`: the server's mods it does not work with; empty when the server refuses it. */
	conflictsWith?: string[];
};

// The server refuses the mod, so the player may as well delete it.
export const isRefused = (step: ServerModStep) =>
	step.action === "disable" && !step.conflictsWith?.length;

const sameId = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

// The installed copy is the one the server asks for, whether it is turned on or not.
export function isServerCopy(mod: ModRecord, required: ServerMod): boolean {
	return (
		mod.Version === required.version &&
		(!mod.PackageHash || mod.PackageHash.toLowerCase() === required.sha256)
	);
}

/**
 * What has to change in an instance so it has the mods a server requires.
 * @param required - The server's mods.
 * @param installed - The instance's mods.
 * @param incompatibleWith - What the packages of mods not installed yet declare, by id.
 * @returns The changes in the order to make them; mods to turn off come first.
 */
export function planServerMods(
	required: ServerMod[],
	installed: ModRecord[],
	incompatibleWith: ReadonlyMap<string, Dependency[]> = new Map(),
): ServerModStep[] {
	const changes: ServerModStep[] = [];
	for (const mod of required) {
		const have = installed.find((item) => sameId(item.Id, mod.id));
		if (!have) changes.push({ action: "install", ...mod });
		else if (!isServerCopy(have, mod)) {
			changes.push({ action: "update", ...mod, installedVersion: have.Version });
		} else if (!have.Enabled) changes.push({ action: "enable", ...mod, name: have.Name });
	}

	const conflict = (other: ModRecord, mod: ServerMod) => {
		const copy = installed.find((item) => sameId(item.Id, mod.id) && isServerCopy(item, mod));
		const declared =
			incompatibleWith.get(mod.id) ??
			(copy?.Incompatible ?? []).map((d) => ({ id: d.Id, requirement: d.Requirement }));
		return (
			declared.some(
				(d) => sameId(d.id, other.Id) && satisfies(other.Version, d.requirement),
			) ||
			(other.Incompatible ?? []).some(
				(d) => sameId(d.Id, mod.id) && satisfies(mod.version, d.Requirement),
			)
		);
	};
	const turnOff = installed.flatMap((other): ServerModStep[] => {
		if (!other.Enabled || required.some((mod) => sameId(mod.id, other.Id))) return [];
		const conflictsWith = required.filter((mod) => conflict(other, mod)).map((m) => m.name);
		return conflictsWith.length > 0
			? [
					{
						action: "disable",
						id: other.Id,
						name: other.Name,
						version: other.Version,
						conflictsWith,
					},
				]
			: [];
	});
	return [...turnOff, ...changes];
}
