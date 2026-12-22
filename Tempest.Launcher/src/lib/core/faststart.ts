// The patches of faststart (Tempest.Utils/docs/faststart.md), by the names
// `TEMPEST_FASTSTART_DISABLE` accepts. `needs` is the patch that one only works with.
export const FASTSTART_PATCHES = [
	{ name: "sleeps" },
	{ name: "login_frames" },
	{ name: "scenes", needs: "login_frames" },
	{ name: "discovery" },
	{ name: "browser_trust" },
	{ name: "rand" },
	{ name: "file_size" },
	{ name: "packages" },
	{ name: "chunks" },
	{ name: "inflate", needs: "chunks" },
	{ name: "graphics" },
	{ name: "opens" },
	{ name: "listing", needs: "opens" },
	{ name: "sounds", needs: "opens" },
	{ name: "crc" },
	{ name: "byte_arrays" },
] as const satisfies readonly { name: string; needs?: string }[];

export type FastStartPatch = (typeof FASTSTART_PATCHES)[number]["name"];

const known = new Set<string>(FASTSTART_PATCHES.map((patch) => patch.name));

/**
 * The value of `TEMPEST_FASTSTART_DISABLE` for the patches switched off in Settings.
 * @param disabled - The stored patch names; unknown ones are dropped.
 * @returns A comma-separated list, or undefined when every patch is on.
 */
export const fastStartupDisableList = (disabled: readonly string[]): string | undefined => {
	const names = disabled.filter((name) => known.has(name));
	return names.length ? names.join(",") : undefined;
};
