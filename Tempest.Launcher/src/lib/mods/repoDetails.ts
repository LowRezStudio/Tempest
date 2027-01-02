import { openUrl } from "$lib/platform/api";
import { compareVersions, isCompatible } from "$lib/utils/version";
import type { RepoMod, RepoVersion } from "$lib/queries/repo";

export type RepoInstallAction = "installed" | "update" | "downgrade" | "install";

// Determine the install button state for a repository version against an installed version.
export function repoInstallAction(version: string, installedVersion?: string): RepoInstallAction {
	if (!installedVersion) return "install";
	const delta = compareVersions(version, installedVersion);
	return delta === 0 ? "installed" : delta > 0 ? "update" : "downgrade";
}

// Pick the newest approved (or pending-latest) version compatible with the active patch.
export function selectPrimaryVersion(
	versions: RepoVersion[],
	latest: RepoVersion | null | undefined,
	isVersionsPending: boolean,
	patch?: string,
): RepoVersion | null {
	return (
		versions.find((v) => isCompatible(v.compat, patch)) ??
		(isVersionsPending && latest && isCompatible(latest.compat, patch) ? latest : null)
	);
}

// Whether the AI disclosure banner has more detail than a single line.
export function hasExpandableAiDisclosure(
	repoMod: Pick<RepoMod, "aiDisclosure" | "aiDisclosureLocked"> | null | undefined,
): boolean {
	const text = repoMod?.aiDisclosure ?? "";
	return text.length > 60 || text.includes("\n") || !!repoMod?.aiDisclosureLocked;
}

// Open external links inside rendered markdown through the Electron host instead of navigating.
export function openProseLink(event: MouseEvent): void {
	const anchor = event.target instanceof Element ? event.target.closest("a") : null;
	const href = anchor?.getAttribute("href");
	if (!href) return;
	event.preventDefault();
	void openUrl(href);
}
