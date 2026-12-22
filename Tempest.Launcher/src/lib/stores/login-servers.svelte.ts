import { SvelteMap } from "svelte/reactivity";
import { invoke } from "$lib/platform/api";
import { persistedJSON } from "./persisted.svelte";
import type { LoginServerDiscovery } from "$ipc/contract";
import type { LoginServer } from "$lib/types/login-server";

const STORAGE_KEY = "loginServers";
const LEGACY_STORAGE_KEY = "communityServers";

export const LOGIN_SERVER_REFRESH_INTERVAL_MS = 24 * 60 * 60 * 1000;
export const DEFAULT_RIFT_SERVER_ID = "builtin:rift";
export const DEFAULT_RIFT_SERVER_URL = "https://rift.lowrezstudio.com";

// Seeded with Rift's discovery data so it is usable offline before the first refresh.
// `lastRefreshedAt` is intentionally omitted so startup refreshes it automatically.
const DEFAULT_RIFT_SERVER: LoginServer = {
	id: DEFAULT_RIFT_SERVER_ID,
	name: "Rift",
	builtin: true,
	baseUrl: DEFAULT_RIFT_SERVER_URL,
	discoveryUrl: "https://rift.lowrezstudio.com/Discovery/Paladins/PC/0.0.0000.0?sandbox=402",
	addresses: ["46.62.140.172"],
	publicKey:
		"3D29654895C8C38B553A9A182CB1217D802AFF9386B012F007BB7D38524BD9BF12A311D2B627A53B48DC6B696BF28B6DC713C6FCF96DF02245265FA9732E52D293CAAD49141FE81AC4D22E0600E9EFE8A74DEF3A890F7F563AB4AE2E0D5DD53024F15E64A790BB6DFFEC428AEAB168CA887FD632A58197245307FEBFA69CCD6EA8571ADC84626804FDA36B49646A6C25EB54317E0A1D2AC886EFA01C729B5EE8B08818FA828C865E107F48D2DDCAE87E28144F757A05D2746FFC61D827CEDCE79E2923761759297CE3C799C2C3FFB39FC58484C393DD8FDF390B1B9560A3EE99AD4E1DDAC512D5B8F4ABE6AA745710AD0B6C12433835240693375C38954344FA",
	rift: {
		name: "Rift",
		description: "Tempest's official custom server.",
		iconUrl: "https://rift.lowrezstudio.com/img/rift-icon.png",
		authTypes: ["password", "ticket"],
		discoveryEndpoint: "https://rift.lowrezstudio.com/Discovery",
		ticketEndpoint: "https://rift.lowrezstudio.com/account/v1/ticket",
		oidc: {
			issuer: "https://rift.lowrezstudio.com/",
			clientId: "rift-launcher",
			grantTypes: ["authorization_code", "refresh_token", "client_credentials"],
			scopes: ["openid", "profile", "email", "ticket", "offline_access"],
			preferredFlow: "authorization_code",
		},
	},
};

function serverNameFromDiscovery(discovery: LoginServerDiscovery): string {
	return discovery.rift?.name ?? new URL(discovery.baseUrl).hostname;
}

function normalizeServers(list: LoginServer[]): LoginServer[] {
	const existingRift = list.find(
		(server) =>
			server.id === DEFAULT_RIFT_SERVER_ID || server.baseUrl === DEFAULT_RIFT_SERVER_URL,
	);
	const rift: LoginServer = existingRift
		? {
				...DEFAULT_RIFT_SERVER,
				...existingRift,
				id: DEFAULT_RIFT_SERVER_ID,
				builtin: true,
				baseUrl: DEFAULT_RIFT_SERVER_URL,
			}
		: DEFAULT_RIFT_SERVER;
	const custom = list.filter(
		(server) =>
			server.id !== DEFAULT_RIFT_SERVER_ID &&
			server.baseUrl !== DEFAULT_RIFT_SERVER_URL &&
			!server.builtin,
	);
	return [rift, ...custom];
}

// Keep server records created by an earlier development build when renaming this feature.
if (typeof window !== "undefined") {
	const legacy = localStorage.getItem(LEGACY_STORAGE_KEY);
	if (legacy !== null) {
		if (localStorage.getItem(STORAGE_KEY) === null) {
			localStorage.setItem(STORAGE_KEY, legacy);
		}
		localStorage.removeItem(LEGACY_STORAGE_KEY);
	}
}

const storedServers = persistedJSON<LoginServer[]>(STORAGE_KEY, [DEFAULT_RIFT_SERVER]);

// Ensure the built-in Rift server is always present even for existing profiles.
if (typeof window !== "undefined") {
	storedServers.value = normalizeServers(storedServers.value);
}

/** Login server details are shared by every instance and saved with launcher settings. */
export const loginServers = {
	get value(): LoginServer[] {
		return normalizeServers(storedServers.value);
	},
	set value(next: LoginServer[]) {
		storedServers.value = normalizeServers(next);
	},
};

export const refreshingLoginServers = new SvelteMap<string, boolean>();
const inflightRefreshes = new Map<string, Promise<RefreshLoginServerResult>>();

export type RefreshLoginServerResult =
	| { ok: true; server: LoginServer }
	| { ok: false; message: string };

/**
 * Adds a newly discovered server or updates an existing entry matching its base URL.
 * @param discovery - Discovery payload returned by `login-server:discover`.
 * @returns The saved server record.
 */
export function upsertLoginServer(discovery: LoginServerDiscovery): LoginServer {
	const current = loginServers.value;
	const existing = current.find((server) => server.baseUrl === discovery.baseUrl);
	const server: LoginServer = {
		...discovery,
		id: existing?.id ?? crypto.randomUUID(),
		name: serverNameFromDiscovery(discovery),
		...(existing?.builtin ? { builtin: true } : {}),
		lastRefreshedAt: Date.now(),
	};
	loginServers.value = existing
		? current.map((item) => (item.id === existing.id ? server : item))
		: [...current, server];
	return server;
}

/**
 * Removes a user-added login server. Built-in default servers are ignored.
 * @param id - ID of the server to remove.
 */
export function removeLoginServer(id: string): void {
	const target = loginServers.value.find((server) => server.id === id);
	if (!target || target.builtin) return;
	loginServers.value = loginServers.value.filter((server) => server.id !== id);
}

/**
 * Re-fetches discovery and Rift auth metadata for one saved login server.
 * @param id - ID of the server to refresh.
 * @returns Whether the refresh succeeded and the updated record or error message.
 */
export function refreshLoginServer(id: string): Promise<RefreshLoginServerResult> {
	const inflight = inflightRefreshes.get(id);
	if (inflight) return inflight;

	const target = loginServers.value.find((server) => server.id === id);
	if (!target) {
		return Promise.resolve({ ok: false, message: "Login server not found." });
	}

	refreshingLoginServers.set(id, true);
	const task = (async (): Promise<RefreshLoginServerResult> => {
		try {
			const result = await invoke("login-server:discover", { url: target.baseUrl });
			if (!result.ok) {
				return { ok: false, message: result.message };
			}
			const server = upsertLoginServer(result.loginServer);
			return { ok: true, server };
		} catch (error) {
			return { ok: false, message: error instanceof Error ? error.message : String(error) };
		} finally {
			refreshingLoginServers.delete(id);
			inflightRefreshes.delete(id);
		}
	})();

	inflightRefreshes.set(id, task);
	return task;
}

/**
 * Refreshes every saved server whose cached config is missing or older than a day.
 * @param options - Set `force: true` to refresh all servers regardless of age.
 */
export async function refreshStaleLoginServers({ force = false } = {}): Promise<void> {
	const now = Date.now();
	const due = loginServers.value.filter(
		(server) =>
			force ||
			!server.lastRefreshedAt ||
			now - server.lastRefreshedAt >= LOGIN_SERVER_REFRESH_INTERVAL_MS,
	);
	await Promise.allSettled(due.map((server) => refreshLoginServer(server.id)));
}
