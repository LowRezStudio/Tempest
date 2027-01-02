import { isCompatible } from "$lib/utils/version";
import type { RepoMod, RepoSort } from "$lib/queries/repo";

export type BrowseFilter = {
	q: string;
	kind: RepoMod["kind"] | null;
	tag: string | null;
	/** Only mods whose latest version runs on the instance's patch */
	compatibleOnly: boolean;
	hideInstalled: boolean;
	featuredOnly: boolean;
	showMemes: boolean;
	sort: RepoSort;
};

/** Tags hidden from Discover by default unless opted in or filtered directly. */
export const HIDDEN_TAGS = ["meme", "joke"] as const;

export const isHiddenTag = (tag: string | null | undefined): boolean =>
	!!tag && (HIDDEN_TAGS as readonly string[]).includes(tag);

export const isMemeMod = (mod: Pick<RepoMod, "meme" | "tags">): boolean =>
	Boolean(mod.meme) || mod.tags.some((t) => (HIDDEN_TAGS as readonly string[]).includes(t));

export const kinds: RepoMod["kind"][] = ["assets", "scripts", "native"];
export const sorts: RepoSort[] = ["downloads", "updated", "created", "name"];

const defaults = (): BrowseFilter => ({
	q: "",
	kind: null,
	tag: null,
	compatibleOnly: true,
	hideInstalled: false,
	featuredOnly: false,
	showMemes: false,
	sort: "downloads",
});

// Module state, so the filters survive switching tabs and instances.
export const browseFilter = $state<BrowseFilter>(defaults());

/** General Mods page state that survives navigating away and back. */
export const browsePageState = $state<{ selectedPatch: string | undefined; scrollTop: number }>({
	selectedPatch: undefined,
	scrollTop: 0,
});

export function clearBrowseFilters() {
	const { sort } = browseFilter;
	Object.assign(browseFilter, { ...defaults(), sort });
}

export type BrowseContext = { patch: string | undefined; installed: Set<string> };

export const compatibleWith = (mod: RepoMod, patch: string | undefined) =>
	!!mod.latest && isCompatible(mod.latest.compat, patch);

export function matches(mod: RepoMod, f: BrowseFilter, ctx: BrowseContext): boolean {
	if (f.featuredOnly && !mod.featured) return false;
	if (!f.showMemes && !isHiddenTag(f.tag) && isMemeMod(mod)) return false;
	if (f.kind && mod.kind !== f.kind) return false;
	if (f.tag && !mod.tags.includes(f.tag)) return false;
	if (f.compatibleOnly && ctx.patch && !compatibleWith(mod, ctx.patch)) return false;
	if (f.hideInstalled && ctx.installed.has(mod.id)) return false;
	const q = f.q.trim().toLowerCase();
	if (q) {
		const hay = [mod.name, mod.summary, mod.id, mod.owner.displayName, ...mod.tags];
		if (!hay.some((h) => h.toLowerCase().includes(q))) return false;
	}
	return true;
}
