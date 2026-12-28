import { createQueries, createQuery, queryOptions, useQueryClient } from "@tanstack/svelte-query";
import { getAppVersion } from "$lib/core/appVersion";
import { fetch, invoke } from "$lib/platform/api";
import { getQueryClient } from "$lib/queries/client";
import { modRepositoryURL } from "$lib/stores/settings.svelte";
import type { Query, QueryClient, QueryKey } from "@tanstack/svelte-query";

// Shapes from mods.lowrezstudio.com/contract/openapi.yaml (camelCase).
export type RepoSigner = {
	fingerprint: string;
	name: string;
	trust: "first-party" | "trusted" | "unknown" | "revoked";
};
export type RepoCompat = { patches: string[]; ranges: { from?: string; to?: string }[] };
/** One `[mod].dependencies` entry of the package; the id `tempest` is the launcher itself. */
export type RepoDependency = { id: string; requirement: string };
export type RepoImage = {
	url: string;
	thumbUrl?: string;
	width: number;
	height: number;
	caption?: string;
};
export type RepoVersion = {
	id: string;
	modId: string;
	version: string;
	status: string;
	changelog: string;
	publishedAt: string | null;
	size: number;
	sha256: string;
	downloadUrl: string;
	signer: RepoSigner | null;
	code: { lua: number; dll: { win32: number; win64: number } };
	compat: RepoCompat;
	dependencies: RepoDependency[];
	/** Where the mod has to be installed; null when the package does not say. */
	side?: "client" | "server" | "both" | null;
	incompatible?: RepoDependency[];
	downloads: number;
	assets?: { banner: RepoImage | null; screenshots: RepoImage[] };
};
export type RepoMod = {
	id: string;
	name: string;
	summary: string;
	kind: "assets" | "scripts" | "native";
	tags: string[];
	icon: string | null;
	owner: { handle: string; displayName: string; avatar: string | null; team: boolean };
	downloads: number;
	featured?: boolean;
	meme?: boolean;
	updatedAt: string;
	latest: RepoVersion | null;
	url: string;
	/** The author asks players to stop using it; absent on repositories without the field. */
	deprecated?: { replacement: string | null; reason: string | null } | null;
	/** How generative AI was used to make it; null when none was declared, absent on repositories without the field. */
	aiDisclosure?: string | null;
	/** A moderator wrote `aiDisclosure`, not the author. */
	aiDisclosureLocked?: boolean;
};
export type RepoPage = { items: RepoMod[]; total: number; page: number; perPage: number };
export type RepoUpdate = {
	id: string;
	installed: string;
	latest: RepoVersion | null;
	updateAvailable: boolean;
	installedRevoked: boolean;
};

/** One mod of a resolved dependency tree (GET .../dependencies). */
export type RepoResolvedDependency = {
	id: string;
	name: string;
	requirements: string[];
	requiredBy: string[];
	resolved: RepoVersion | null;
	problem: "not_found" | "no_match" | null;
};
export type RepoResolution = {
	id: string;
	version: string;
	patch: string | null;
	tempest: { requirement: string; requiredBy: string }[];
	items: RepoResolvedDependency[];
};

export type RepoSort = "updated" | "downloads" | "created" | "name";
export type RepoTag = { tag: string; count: number };
export type RepoModDetail = RepoMod & { readme: string };

export class RepoHttpError extends Error {
	readonly status: number;

	constructor(path: string, status: number) {
		super(`${path}: HTTP ${status}`);
		this.name = "RepoHttpError";
		this.status = status;
	}
}

export const repoBase = () => modRepositoryURL.value.replace(/\/$/, "");

const MIN = 60_000;
const REPO_DEFAULTS = {
	gcTime: 30 * MIN,
	refetchOnWindowFocus: false,
	retry: retryRepoQuery,
} as const;

export const repoKeys = {
	catalogs: (base: string) => ["repo", "catalog", base] as const,
	catalog: (base: string, sort: RepoSort) => ["repo", "catalog", base, sort] as const,
	tags: (base: string) => ["repo", "tags", base] as const,
	mod: (base: string, id: string) => ["repo", "mod", base, id] as const,
	versions: (base: string, id: string) => ["repo", "versions", base, id] as const,
	updates: (base: string, patch: string, mods: { id: string; version: string }[]) =>
		["repo", "updates", base, patch, mods.map((m) => `${m.id}@${m.version}`).sort()] as const,
};

function retryRepoQuery(failureCount: number, error: unknown): boolean {
	if (error instanceof RepoHttpError && error.status >= 400 && error.status < 500) {
		return false;
	}
	return failureCount < 1;
}

async function get<T>(path: string, init?: RequestInit): Promise<T> {
	const controller = new AbortController();
	const timeout = setTimeout(() => controller.abort(), 15_000);
	const signal = init?.signal
		? AbortSignal.any([controller.signal, init.signal])
		: controller.signal;
	try {
		const res = await fetch(`${repoBase()}${path}`, { ...init, signal });
		if (!res.ok) throw new RepoHttpError(path, res.status);
		return (await res.json()) as T;
	} finally {
		clearTimeout(timeout);
	}
}

// The whole listed catalog in the server's order (including meme/joke mods, filtered locally so
// toggling them is instant). Creation dates are not in the listing, hence the server sort.
export async function getRepoCatalog(sort: RepoSort, signal?: AbortSignal): Promise<RepoMod[]> {
	const first = await get<RepoPage>(`/api/v1/mods?sort=${sort}&memes=1&page=1&per_page=60`, {
		signal,
	});
	if (first.items.length === 0 || first.items.length >= first.total) {
		return first.items;
	}
	const perPage = first.perPage || 60;
	const lastPage = Math.min(20, Math.ceil(first.total / perPage));
	const pages = Array.from({ length: Math.max(0, lastPage - 1) }, (_, i) => i + 2);
	const rest = await Promise.all(
		pages.map((page) =>
			get<RepoPage>(`/api/v1/mods?sort=${sort}&memes=1&page=${page}&per_page=${perPage}`, {
				signal,
			}),
		),
	);
	return [...first.items, ...rest.flatMap((p) => p.items)];
}

export function getRepoTags(signal?: AbortSignal): Promise<RepoTag[]> {
	return get("/api/v1/tags", { signal });
}

export function getRepoMod(id: string, signal?: AbortSignal): Promise<RepoModDetail> {
	return get(`/api/v1/mods/${encodeURIComponent(id)}`, { signal });
}

export function getRepoVersions(id: string, signal?: AbortSignal): Promise<RepoVersion[]> {
	return get(`/api/v1/mods/${encodeURIComponent(id)}/versions`, { signal });
}

// What a version needs, resolved by the repository to installable versions (dependencies of
// dependencies included) for the instance's patch and this launcher's version.
export function getRepoDependencies(
	id: string,
	version: string,
	patch: string | undefined,
	tempest: string,
): Promise<RepoResolution> {
	const query = new URLSearchParams({ tempest });
	if (patch) query.set("patch", patch);
	return get(
		`/api/v1/mods/${encodeURIComponent(id)}/versions/${encodeURIComponent(version)}/dependencies?${query}`,
	);
}

// POSTs go through the main process: the repository drops bodies sent with the renderer's Origin.
function post(path: string, body: unknown): Promise<{ status: number; body: string }> {
	return invoke("repo:post-json", { url: `${repoBase()}${path}`, body });
}

// Newest compatible version for each installed mod (one this launcher can run: the server
// skips versions whose `tempest` requirement is newer); unknown ids are omitted by the server.
export async function checkRepoUpdates(
	patch: string,
	mods: { id: string; version: string }[],
): Promise<RepoUpdate[]> {
	if (!patch || mods.length === 0) return [];
	const tempest = await getAppVersion().catch(() => undefined);
	const res = await post("/api/v1/updates", { patch, tempest, mods: mods.slice(0, 200) });
	if (res.status !== 200) throw new Error(`/api/v1/updates: HTTP ${res.status}`);
	return JSON.parse(res.body) as RepoUpdate[];
}

export type RepoBugReport = { threadUrl: string | null };

// Anonymous "get help" report on a mod: the server opens (or appends to) a Discord
// help thread. Error responses carry the server's `{error, message}`; its message is
// what the user sees (e.g. the one-per-mod-per-day limit).
export async function reportRepoBug(
	id: string,
	input: { body: string; version?: string; gameVersion?: string },
): Promise<RepoBugReport> {
	const res = await post(`/api/v1/mods/${encodeURIComponent(id)}/bugs`, {
		...input,
		source: "launcher",
	});
	const parsed = (() => {
		try {
			return JSON.parse(res.body) as unknown;
		} catch {
			return null;
		}
	})();
	if (res.status < 200 || res.status >= 300) {
		throw new Error((parsed as { message?: string } | null)?.message ?? `HTTP ${res.status}`);
	}
	return parsed as RepoBugReport;
}

// The URL the launcher downloads from: counted by the repository, redirects to the CDN.
export function repoDownloadUrl(modId: string, version: string): string {
	return `${repoBase()}/api/v1/mods/${encodeURIComponent(modId)}/versions/${encodeURIComponent(version)}/download`;
}

export const repoCatalogQueryOptions = (base: string, sort: RepoSort) =>
	queryOptions({
		...REPO_DEFAULTS,
		queryKey: repoKeys.catalog(base, sort),
		queryFn: ({ signal }) => getRepoCatalog(sort, signal),
		staleTime: 5 * MIN,
	});

export const repoTagsQueryOptions = (base: string) =>
	queryOptions({
		...REPO_DEFAULTS,
		queryKey: repoKeys.tags(base),
		queryFn: ({ signal }) => getRepoTags(signal),
		staleTime: 15 * MIN,
	});

export const repoModQueryOptions = (base: string, id: string) =>
	queryOptions({
		...REPO_DEFAULTS,
		queryKey: repoKeys.mod(base, id),
		queryFn: async ({ signal }): Promise<RepoModDetail | null> => {
			try {
				return await getRepoMod(id, signal);
			} catch (error) {
				if (error instanceof RepoHttpError && error.status === 404) return null;
				throw error;
			}
		},
		staleTime: 10 * MIN,
	});

export const repoVersionsQueryOptions = (base: string, id: string) =>
	queryOptions({
		...REPO_DEFAULTS,
		queryKey: repoKeys.versions(base, id),
		queryFn: ({ signal }) => getRepoVersions(id, signal),
		staleTime: 5 * MIN,
	});

const sorters: Partial<Record<RepoSort, (a: RepoMod, b: RepoMod) => number>> = {
	downloads: (a, b) => b.downloads - a.downloads,
	updated: (a, b) => Date.parse(b.updatedAt) - Date.parse(a.updatedAt),
	name: (a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" }),
};

const cachedCatalog = (qc: QueryClient, base: string) =>
	qc
		.getQueriesData<RepoMod[]>({ queryKey: repoKeys.catalogs(base) })
		.find(([, d]) => d?.length)?.[1];

const catalogPlaceholder = (
	qc: QueryClient,
	base: string,
	id: string,
): RepoModDetail | undefined => {
	const mod = cachedCatalog(qc, base)?.find((m) => m.id === id);
	return mod ? { ...mod, readme: "" } : undefined;
};

export function prefetchRepoDiscover(sort: RepoSort): void {
	const client = getQueryClient();
	if (!client) return;
	const base = repoBase();
	void client.prefetchQuery(repoCatalogQueryOptions(base, sort));
	void client.prefetchQuery(repoTagsQueryOptions(base));
}

export function prefetchRepoCatalogSort(sort: RepoSort): void {
	void getQueryClient()?.prefetchQuery(repoCatalogQueryOptions(repoBase(), sort));
}

export function prefetchRepoMod(modId: string): void {
	const client = getQueryClient();
	if (!client) return;
	const base = repoBase();
	void client.prefetchQuery(repoModQueryOptions(base, modId));
	void client.prefetchQuery(repoVersionsQueryOptions(base, modId));
}

export function fetchRepoMod(id: string): Promise<RepoModDetail | null> {
	const client = getQueryClient();
	if (client) return client.fetchQuery(repoModQueryOptions(repoBase(), id));
	return getRepoMod(id).catch((error: unknown) => {
		if (error instanceof RepoHttpError && error.status === 404) return null;
		throw error;
	});
}

export function fetchRepoVersions(id: string): Promise<RepoVersion[]> {
	const client = getQueryClient();
	if (client) return client.fetchQuery(repoVersionsQueryOptions(repoBase(), id));
	return getRepoVersions(id);
}

export const createRepoCatalogQuery = (sort: () => RepoSort) => {
	const queryClient = useQueryClient();
	return createQuery(() => {
		const base = repoBase();
		const s = sort();
		return {
			...repoCatalogQueryOptions(base, s),
			placeholderData: (previous, previousQuery) => {
				const source =
					previousQuery?.queryKey[2] === base && previous
						? previous
						: cachedCatalog(queryClient, base);
				const cmp = sorters[s];
				return source ? (cmp ? [...source].sort(cmp) : source) : undefined;
			},
		};
	});
};

export const createRepoTagsQuery = () => createQuery(() => repoTagsQueryOptions(repoBase()));

export const createRepoModQuery = (
	id: () => string | null,
	enabled: () => boolean = () => true,
) => {
	const queryClient = useQueryClient();
	return createQuery(() => {
		const base = repoBase();
		const modId = id();
		return {
			...repoModQueryOptions(base, modId ?? ""),
			enabled: enabled() && !!modId,
			placeholderData: () =>
				modId ? catalogPlaceholder(queryClient, base, modId) : undefined,
		};
	});
};

export const createRepoVersionsQuery = (
	id: () => string | null,
	enabled: () => boolean = () => true,
) =>
	createQuery(() => ({
		...repoVersionsQueryOptions(repoBase(), id() ?? ""),
		enabled: enabled() && !!id(),
	}));

// Repository entries of installed mods, by id. Each one goes through the per-mod cache entry
// RepoModModal uses, so opening a mod's page does not fetch it again.
export const createRepoModsQuery = (ids: () => string[]) => {
	const queryClient = useQueryClient();
	return createQueries(() => {
		const base = repoBase();
		const unique = [...new Set(ids())].sort();
		return {
			queries: unique.map((id) => ({
				...repoModQueryOptions(base, id),
				placeholderData: () => catalogPlaceholder(queryClient, base, id),
			})),
			combine: (results) => {
				const data = new Map<string, RepoMod>();
				const pendingIds = new Set<string>();
				for (const [i, r] of results.entries()) {
					if (r.data) data.set(unique[i]!, r.data);
					if (r.isPending) pendingIds.add(unique[i]!);
				}
				return { data, pendingIds, isPending: pendingIds.size > 0 };
			},
		};
	});
};

// How many approved versions each installed mod has on the repository, by id. Goes through the
// per-mod versions entry RepoModModal reads, so its Versions tab opens without a fetch.
export const createRepoVersionCountsQuery = (ids: () => string[]) =>
	createQueries(() => {
		const base = repoBase();
		const unique = [...new Set(ids())].sort();
		return {
			queries: unique.map((id) => ({
				...repoVersionsQueryOptions(base, id),
				select: (versions: RepoVersion[]) =>
					versions.filter((v) => v.status === "approved").length,
			})),
			combine: (results) => ({
				data: new Map(
					results.flatMap((r, i) =>
						r.data !== undefined ? [[unique[i]!, r.data] as const] : [],
					),
				),
				isPending: results.some((r) => r.isPending),
			}),
		};
	});

// The installed mods the repository can have updates for: it keys on manifest ids (V2 mods).
export const updatableMods = (mods: { Kind: string; Id: string; Version: string }[]) =>
	mods.filter((mod) => mod.Kind === "V2").map((mod) => ({ id: mod.Id, version: mod.Version }));

export const repoUpdatesKey = (patch: string, mods: { id: string; version: string }[]) =>
	repoKeys.updates(repoBase(), patch, mods);

export const createRepoUpdatesQuery = (
	input: () => { patch: string; mods: { id: string; version: string }[] },
) =>
	createQuery(() => {
		const base = repoBase();
		const { patch, mods } = input();
		return {
			queryKey: repoKeys.updates(base, patch, mods),
			queryFn: () => checkRepoUpdates(patch, mods),
			enabled: !!patch && mods.length > 0,
			staleTime: 10 * 60_000,
			gcTime: 30 * 60_000,
			retry: retryRepoQuery,
			// An install changes the key; the list must not empty out until the new answer is in.
			placeholderData: (
				previous: RepoUpdate[] | undefined,
				previousQuery: Query<RepoUpdate[], Error, RepoUpdate[], QueryKey> | undefined,
			) =>
				previousQuery?.queryKey[2] === base && previousQuery?.queryKey[3] === patch
					? previous
					: undefined,
		};
	});
