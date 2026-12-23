// The patches of faststart (Tempest.Utils/docs/faststart.md), by the names
// `TEMPEST_FASTSTART_DISABLE` accepts. `needs` is the patch that one only works with;
// an `experimental` one is off unless `TEMPEST_FASTSTART_ENABLE` names it.
export const FASTSTART_PATCHES = [
	{ name: "sleeps" },
	{ name: "login_frames" },
	{ name: "scenes", needs: "login_frames" },
	{ name: "discovery", experimental: true },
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
] as const satisfies readonly { name: string; needs?: string; experimental?: boolean }[];

export type FastStartPatch = (typeof FASTSTART_PATCHES)[number]["name"];

const isExperimental = (patch: (typeof FASTSTART_PATCHES)[number]) => "experimental" in patch;
const known = new Set<string>(
	FASTSTART_PATCHES.filter((patch) => !isExperimental(patch)).map((patch) => patch.name),
);
const experimental = new Set<string>(
	FASTSTART_PATCHES.filter(isExperimental).map((patch) => patch.name),
);

/**
 * The value of `TEMPEST_FASTSTART_DISABLE` for the patches switched off in Settings.
 * @param disabled - The stored patch names; unknown and experimental ones are dropped.
 * @returns A comma-separated list, or undefined when every patch is on.
 */
export const fastStartupDisableList = (disabled: readonly string[]): string | undefined => {
	const names = disabled.filter((name) => known.has(name));
	return names.length ? names.join(",") : undefined;
};

/**
 * The value of `TEMPEST_FASTSTART_ENABLE` for the experimental patches switched on in Settings.
 * @param enabled - The stored patch names; any that is not experimental is dropped.
 * @returns A comma-separated list, or undefined when none is on.
 */
export const fastStartupEnableList = (enabled: readonly string[]): string | undefined => {
	const names = enabled.filter((name) => experimental.has(name));
	return names.length ? names.join(",") : undefined;
};
