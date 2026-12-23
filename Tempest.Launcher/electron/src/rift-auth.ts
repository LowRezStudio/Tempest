// Rift OpenID Connect authentication and one-time game ticket exchange.
// Implements ~/Projects/Kyiro/rift-server/docs/tempest-auth.md using oauth4webapi.
// Tokens and tickets stay strictly host-side and are never logged.
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { app, safeStorage } from "electron";
import { ResponseBodyError } from "oauth4webapi";
import { handle } from "./ipc/handle.js";
import { electronFetch, fetchRiftDiscovery } from "./login-servers.js";
import {
	AccountBannedError,
	ModsRefusedError,
	SignInRequiredError,
	TicketUnauthorizedError,
	accountBannedError,
	buildPkceAuthorizationRequest,
	completeAuthCodeFlow,
	computeTokenRefreshDelayMs,
	createLoopbackCallbackServer,
	describeOidcError,
	discoverOidc,
	exchangeTicket,
	fetchServerMods,
	initiateDeviceFlow,
	isInvalidGrantError,
	performPasswordFlow,
	performRefreshGrant,
	performTokenRevocation,
	pollDeviceFlow,
	resolveAccountIdentity,
	type LoopbackCallbackServer,
	type OAuthContext,
	type PkceAuthorizationRequest,
} from "./rift-core.js";
import type { RiftAccount, RiftAccountList, RiftLoginStartResult } from "./ipc/contract.js";
import type * as oauth from "oauth4webapi";

type StoredRiftAccount = {
	serverUrl: string;
	accountId: string;
	displayName: string;
	refreshToken: string;
	addedAt: number;
	lastUsedAt: number | null;
};

type RiftAccountFile = {
	selectedByServer: Record<string, string>;
	accounts: StoredRiftAccount[];
};

type CachedToken = { token: string; expiresAt: number };

type PendingLoginSession = {
	serverUrl: string;
	ctx: OAuthContext;
	controller: AbortController;
	cleanup: () => Promise<void>;
	promise: Promise<oauth.TokenEndpointResponse>;
};

const ENCRYPTED_PREFIX = "enc:v1:";
const accountsPath = () => path.join(app.getPath("userData"), "rift", "accounts.json");

function normalizeServerUrl(input: string): string {
	return new URL(input.trim()).origin;
}

function cacheKey(serverUrl: string, accountId: string): string {
	return `${serverUrl}\0${accountId}`;
}

function protectToken(token: string): string {
	if (!safeStorage.isEncryptionAvailable()) return token;
	return ENCRYPTED_PREFIX + safeStorage.encryptString(token).toString("base64");
}

function unprotectToken(stored: unknown): string | null {
	if (typeof stored !== "string" || !stored) return null;
	if (!stored.startsWith(ENCRYPTED_PREFIX)) return stored;
	try {
		return safeStorage.decryptString(
			Buffer.from(stored.slice(ENCRYPTED_PREFIX.length), "base64"),
		);
	} catch {
		return null;
	}
}

function isStoredAccount(value: unknown): value is StoredRiftAccount {
	if (!value || typeof value !== "object") return false;
	const account = value as Partial<StoredRiftAccount>;
	return (
		typeof account.serverUrl === "string" &&
		!!account.serverUrl &&
		typeof account.accountId === "string" &&
		!!account.accountId &&
		typeof account.displayName === "string" &&
		typeof account.refreshToken === "string" &&
		!!account.refreshToken
	);
}

function readAccounts(): RiftAccountFile {
	try {
		const parsed = JSON.parse(
			fs.readFileSync(accountsPath(), "utf8"),
		) as Partial<RiftAccountFile>;
		const accounts = Array.isArray(parsed.accounts)
			? parsed.accounts
					.map((entry: unknown) =>
						entry && typeof entry === "object"
							? {
									...entry,
									refreshToken: unprotectToken(
										(entry as { refreshToken?: unknown }).refreshToken,
									),
								}
							: entry,
					)
					.filter(isStoredAccount)
			: [];
		const selectedByServer: Record<string, string> = {};
		if (parsed.selectedByServer && typeof parsed.selectedByServer === "object") {
			for (const [serverUrl, accountId] of Object.entries(parsed.selectedByServer)) {
				if (
					typeof accountId === "string" &&
					accounts.some((a) => a.serverUrl === serverUrl && a.accountId === accountId)
				) {
					selectedByServer[serverUrl] = accountId;
				}
			}
		}
		return { selectedByServer, accounts };
	} catch {
		return { selectedByServer: {}, accounts: [] };
	}
}

function writeAccounts(file: RiftAccountFile): void {
	const target = accountsPath();
	fs.mkdirSync(path.dirname(target), { recursive: true, mode: 0o700 });
	const temporary = `${target}.tmp`;
	const stored: RiftAccountFile = {
		selectedByServer: file.selectedByServer,
		accounts: file.accounts.map((account) => ({
			...account,
			refreshToken: protectToken(account.refreshToken),
		})),
	};
	fs.writeFileSync(temporary, JSON.stringify(stored, null, "\t"), { mode: 0o600 });
	fs.renameSync(temporary, target);
}

let writes: Promise<unknown> = Promise.resolve();

function mutateAccounts<T>(change: (file: RiftAccountFile) => T): Promise<T> {
	const next = writes.then(() => {
		const file = readAccounts();
		const result = change(file);
		writeAccounts(file);
		return result;
	});
	writes = next.catch(() => {});
	return next;
}

const summarize = (account: StoredRiftAccount): RiftAccount => ({
	accountId: account.accountId,
	serverUrl: account.serverUrl,
	displayName: account.displayName,
	addedAt: account.addedAt,
	lastUsedAt: account.lastUsedAt,
});

function listAccountsForServer(serverUrl: string): RiftAccountList {
	const normalized = normalizeServerUrl(serverUrl);
	const file = readAccounts();
	const accounts = file.accounts.filter((entry) => entry.serverUrl === normalized);
	const selectedId =
		accounts.find((entry) => entry.accountId === file.selectedByServer[normalized])
			?.accountId ??
		accounts[0]?.accountId ??
		null;
	return { accounts: accounts.map(summarize), selectedId };
}

const accessTokens = new Map<string, CachedToken>();
const refreshing = new Map<string, Promise<CachedToken>>();
const refreshTimers = new Map<string, ReturnType<typeof setTimeout>>();
const pendingLogins = new Map<string, PendingLoginSession>();

function clearRefreshTimer(key: string): void {
	const existing = refreshTimers.get(key);
	if (existing) {
		clearTimeout(existing);
		refreshTimers.delete(key);
	}
}

function scheduleProactiveRefresh(serverUrl: string, accountId: string, delayMs: number): void {
	const key = cacheKey(serverUrl, accountId);
	clearRefreshTimer(key);
	if (delayMs <= 0) return;

	// setTimeout caps at 2^31 - 1 ms (~24.8 days).
	const safeDelay = Math.min(delayMs, 2_147_483_647);
	const timer = setTimeout(() => {
		refreshTimers.delete(key);
		const stored = readAccounts().accounts.find(
			(entry) => entry.serverUrl === serverUrl && entry.accountId === accountId,
		);
		if (!stored) return;
		void accessTokenFor(serverUrl, stored, true).catch(() => {
			// Best effort: transient failures will be retried on the next launch.
		});
	}, safeDelay);
	timer.unref?.();
	refreshTimers.set(key, timer);
}

function rememberAccessToken(
	serverUrl: string,
	accountId: string,
	tokens: oauth.TokenEndpointResponse,
): CachedToken {
	const expiresIn = typeof tokens.expires_in === "number" ? tokens.expires_in : 1800;
	const delayMs = computeTokenRefreshDelayMs(expiresIn);
	const cached: CachedToken = {
		token: tokens.access_token,
		expiresAt: Date.now() + delayMs,
	};
	accessTokens.set(cacheKey(serverUrl, accountId), cached);
	scheduleProactiveRefresh(serverUrl, accountId, delayMs);
	return cached;
}

async function saveAuthenticatedAccount(
	serverUrl: string,
	ctx: OAuthContext,
	tokens: oauth.TokenEndpointResponse,
): Promise<RiftAccount> {
	const identity = await resolveAccountIdentity(ctx, tokens);
	const refreshToken = tokens.refresh_token;
	const stored = await mutateAccounts((file) => {
		const existing = file.accounts.find(
			(entry) => entry.serverUrl === serverUrl && entry.accountId === identity.accountId,
		);
		const tokenToPersist = refreshToken ?? existing?.refreshToken;
		if (!tokenToPersist) {
			throw new Error("The identity provider did not return a refresh token.");
		}
		const account: StoredRiftAccount = {
			serverUrl,
			accountId: identity.accountId,
			displayName: identity.displayName,
			refreshToken: tokenToPersist,
			addedAt: existing?.addedAt ?? Date.now(),
			lastUsedAt: existing?.lastUsedAt ?? null,
		};
		file.accounts = [
			...file.accounts.filter(
				(entry) =>
					!(entry.serverUrl === serverUrl && entry.accountId === identity.accountId),
			),
			account,
		];
		file.selectedByServer[serverUrl] = identity.accountId;
		return account;
	});
	rememberAccessToken(serverUrl, identity.accountId, tokens);
	return summarize(stored);
}

async function refreshSession(serverUrl: string, account: StoredRiftAccount): Promise<CachedToken> {
	const key = cacheKey(serverUrl, account.accountId);
	const ctx = await discoverOidc(serverUrl, { fetchImpl: electronFetch });
	let tokens: oauth.TokenEndpointResponse;
	try {
		tokens = await performRefreshGrant(ctx, account.refreshToken);
	} catch (error) {
		if (isInvalidGrantError(error)) {
			accessTokens.delete(key);
			clearRefreshTimer(key);
			throw new SignInRequiredError(
				`Your session for ${account.displayName} has expired. Sign in again.`,
			);
		}
		const banned = error instanceof ResponseBodyError ? accountBannedError(error.cause) : null;
		if (banned) throw banned;
		throw new Error(describeOidcError(error, "Could not refresh the session."));
	}

	await mutateAccounts((file) => {
		const stored = file.accounts.find(
			(entry) => entry.serverUrl === serverUrl && entry.accountId === account.accountId,
		);
		if (!stored) return;
		if (tokens.refresh_token) stored.refreshToken = tokens.refresh_token;
	});

	return rememberAccessToken(serverUrl, account.accountId, tokens);
}

async function accessTokenFor(
	serverUrl: string,
	account: StoredRiftAccount,
	forceRefresh = false,
): Promise<string> {
	const key = cacheKey(serverUrl, account.accountId);
	if (!forceRefresh) {
		const cached = accessTokens.get(key);
		if (cached && cached.expiresAt > Date.now()) return cached.token;
	}

	const pending = refreshing.get(key);
	if (pending) return (await pending).token;

	const refresh = refreshSession(serverUrl, account).finally(() => refreshing.delete(key));
	refreshing.set(key, refresh);
	return (await refresh).token;
}

export function abortPendingRiftLogins(): void {
	for (const [sessionId, session] of pendingLogins) {
		session.controller.abort();
		void session.cleanup().catch(() => {});
		pendingLogins.delete(sessionId);
	}
	for (const [key, timer] of refreshTimers) {
		clearTimeout(timer);
		refreshTimers.delete(key);
	}
}

handle("rift-auth:accounts", (_event, { serverUrl }) => listAccountsForServer(serverUrl));

handle("rift-auth:start-login", async (_event, { serverUrl }): Promise<RiftLoginStartResult> => {
	const normalized = normalizeServerUrl(serverUrl);
	const ctx = await discoverOidc(normalized, { fetchImpl: electronFetch });
	const scope = ctx.metadata.scopes.join(" ");
	const flow = ctx.metadata.preferredFlow;

	if (!flow) {
		throw new Error("The OpenID provider does not advertise a supported login flow.");
	}

	// Preferred order: device_code -> authorization_code -> password
	if (flow === "device_code") {
		const device = await initiateDeviceFlow(ctx, scope);
		const controller = new AbortController();
		const sessionId = crypto.randomUUID();
		const promise = pollDeviceFlow(ctx, device.raw, controller.signal);
		// Prevent unhandled rejections if the caller cancels or never awaits completion.
		promise.catch(() => {});

		pendingLogins.set(sessionId, {
			serverUrl: normalized,
			ctx,
			controller,
			cleanup: async () => {},
			promise,
		});

		return {
			flow: "device_code",
			sessionId,
			verificationUri: device.verificationUri,
			...(device.verificationUriComplete
				? { verificationUriComplete: device.verificationUriComplete }
				: {}),
			userCode: device.userCode,
			expiresIn: device.expiresIn,
			interval: device.interval,
		};
	}

	if (flow === "authorization_code") {
		const controller = new AbortController();
		const loopback: LoopbackCallbackServer = await createLoopbackCallbackServer({
			signal: controller.signal,
		});
		let pkce: PkceAuthorizationRequest;
		try {
			pkce = await buildPkceAuthorizationRequest(ctx, loopback.redirectUri, scope);
		} catch (error) {
			await loopback.close();
			throw error;
		}
		const sessionId = crypto.randomUUID();
		const promise = loopback
			.waitForCallback()
			.then((callbackUrl) => completeAuthCodeFlow(ctx, callbackUrl, pkce, controller.signal));
		promise.catch(() => {});

		pendingLogins.set(sessionId, {
			serverUrl: normalized,
			ctx,
			controller,
			cleanup: () => loopback.close(),
			promise,
		});

		return {
			flow: "authorization_code",
			sessionId,
			authorizationUrl: pkce.authorizationUrl,
		};
	}

	return {
		flow: "password",
		serverUrl: normalized,
	};
});

handle("rift-auth:complete-login", async (_event, { sessionId }): Promise<RiftAccount> => {
	const session = pendingLogins.get(sessionId);
	if (!session) {
		throw new Error("That sign-in session is no longer active. Try again.");
	}
	try {
		const tokens = await session.promise;
		return await saveAuthenticatedAccount(session.serverUrl, session.ctx, tokens);
	} catch (error) {
		throw new Error(describeOidcError(error, "Sign-in failed."));
	} finally {
		pendingLogins.delete(sessionId);
		await session.cleanup().catch(() => {});
	}
});

handle(
	"rift-auth:password-login",
	async (_event, { serverUrl, username, password }): Promise<RiftAccount> => {
		const normalized = normalizeServerUrl(serverUrl);
		const trimmedUser = username.trim();
		if (!trimmedUser || !password) {
			throw new Error("Enter your username and password.");
		}
		const ctx = await discoverOidc(normalized, { fetchImpl: electronFetch });
		if (ctx.metadata.preferredFlow !== "password") {
			throw new Error("This server does not use password login.");
		}
		const scope = ctx.metadata.scopes.join(" ");
		try {
			const tokens = await performPasswordFlow(ctx, trimmedUser, password, scope);
			return await saveAuthenticatedAccount(normalized, ctx, tokens);
		} catch (error) {
			throw new Error(describeOidcError(error, "Sign-in failed."));
		}
	},
);

handle("rift-auth:cancel-login", async (_event, { sessionId }) => {
	const session = pendingLogins.get(sessionId);
	if (!session) return;
	pendingLogins.delete(sessionId);
	session.controller.abort();
	await session.cleanup().catch(() => {});
});

handle("rift-auth:select", (_event, { serverUrl, accountId }) => {
	const normalized = normalizeServerUrl(serverUrl);
	return mutateAccounts((file) => {
		if (!file.accounts.some((a) => a.serverUrl === normalized && a.accountId === accountId)) {
			throw new Error("That account is not signed in anymore.");
		}
		file.selectedByServer[normalized] = accountId;
	});
});

handle("rift-auth:remove", async (_event, { serverUrl, accountId }) => {
	const normalized = normalizeServerUrl(serverUrl);
	const account = readAccounts().accounts.find(
		(entry) => entry.serverUrl === normalized && entry.accountId === accountId,
	);
	if (account) {
		try {
			const ctx = await discoverOidc(normalized, { fetchImpl: electronFetch });
			await performTokenRevocation(ctx, account.refreshToken);
		} catch {
			// Best-effort revocation; still forget the local account.
		}
	}
	const key = cacheKey(normalized, accountId);
	accessTokens.delete(key);
	refreshing.delete(key);
	clearRefreshTimer(key);
	await mutateAccounts((file) => {
		file.accounts = file.accounts.filter(
			(entry) => !(entry.serverUrl === normalized && entry.accountId === accountId),
		);
		if (file.selectedByServer[normalized] === accountId) {
			const next = file.accounts.find((entry) => entry.serverUrl === normalized);
			if (next) {
				file.selectedByServer[normalized] = next.accountId;
			} else {
				delete file.selectedByServer[normalized];
			}
		}
	});
	return listAccountsForServer(normalized);
});

handle("rift-auth:launch-args", async (_event, { serverUrl, accountId, mods }) => {
	const normalized = normalizeServerUrl(serverUrl);
	try {
		const rift = await fetchRiftDiscovery(normalized);
		if (!rift || !rift.authTypes.includes("ticket") || !rift.ticketEndpoint) {
			return [];
		}

		const file = readAccounts();
		const id = accountId ?? file.selectedByServer[normalized];
		const account =
			file.accounts.find(
				(entry) => entry.serverUrl === normalized && entry.accountId === id,
			) ?? file.accounts.find((entry) => entry.serverUrl === normalized);
		if (!account) {
			throw new SignInRequiredError("Sign in to this server before launching.");
		}

		const ticketEndpoint = rift.ticketEndpoint;
		// Always refresh on launch so the ticket request uses a fresh access token.
		const token = await accessTokenFor(normalized, account, true);
		let issued: { ticket: string; expiresIn: number };
		try {
			issued = await exchangeTicket(ticketEndpoint, token, mods, electronFetch);
		} catch (error) {
			if (error instanceof TicketUnauthorizedError) {
				const key = cacheKey(normalized, account.accountId);
				accessTokens.delete(key);
				clearRefreshTimer(key);
				throw new SignInRequiredError(
					`Your session for ${account.displayName} was rejected. Sign in again.`,
				);
			}
			throw error;
		}

		await mutateAccounts((draft) => {
			const stored = draft.accounts.find(
				(entry) => entry.serverUrl === normalized && entry.accountId === account.accountId,
			);
			if (stored) stored.lastUsedAt = Date.now();
		});

		return ["-user=unused", `-pass=${issued.ticket}`];
	} catch (error) {
		if (error instanceof AccountBannedError) return { ban: error.ban };
		if (error instanceof ModsRefusedError) return { modsRefused: error.refusal };
		if (error instanceof SignInRequiredError) return null;
		throw error;
	}
});

handle("rift-mods:required", async (_event, { serverUrl }) => {
	const rift = await fetchRiftDiscovery(normalizeServerUrl(serverUrl));
	return rift?.modsEndpoint ? await fetchServerMods(rift.modsEndpoint, electronFetch) : null;
});
