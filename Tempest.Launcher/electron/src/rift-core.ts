// Pure Rift Auth & OpenID Connect core (no Electron imports so it can be unit-tested directly).
// Implements ~/Projects/Kyiro/rift-server/docs/tempest-auth.md using oauth4webapi.
import http from "node:http";
import * as oauth from "oauth4webapi";
import type {
	RiftAuthType,
	EnabledMod,
	RiftBan,
	RiftDiscovery,
	RiftOidcFlow,
	RiftOidcMetadata,
	RiftModsRefusal,
	ServerMod,
} from "./ipc/contract.js";
import type { AddressInfo } from "node:net";

export const DEFAULT_CLIENT_ID = "rift-launcher";
export const DEVICE_CODE_GRANT = "urn:ietf:params:oauth:grant-type:device_code";
export const DISCOVERY_SUFFIX = "/Paladins/PC/0.0.0000.0?sandbox=402";
export const REQUEST_TIMEOUT_MS = 15_000;
export const LOOPBACK_CALLBACK_PATH = "/callback";
export const TOKEN_REFRESH_LEAD_SECONDS = 60;
const DEFAULT_CALLBACK_TIMEOUT_MS = 5 * 60 * 1000;
const PREFERRED_SCOPES = ["openid", "profile", "email", "ticket", "offline_access"] as const;

/**
 * Computes when to refresh an access token before it expires, leading by up to
 * 60 seconds (or 20% of the lifetime for short-lived tokens).
 * @param expiresInSeconds - Token lifetime in seconds from the token endpoint.
 * @returns Delay in milliseconds before the token should be refreshed.
 */
export function computeTokenRefreshDelayMs(expiresInSeconds: number): number {
	const safeSeconds =
		Number.isFinite(expiresInSeconds) && expiresInSeconds > 0 ? expiresInSeconds : 0;
	const leadSeconds = Math.min(TOKEN_REFRESH_LEAD_SECONDS, Math.floor(safeSeconds * 0.2));
	return Math.max(0, safeSeconds - leadSeconds) * 1000;
}

export type OAuthContext = {
	as: oauth.AuthorizationServer;
	client: oauth.Client;
	clientAuth: oauth.ClientAuth;
	allowInsecure: boolean;
	metadata: RiftOidcMetadata;
	fetchImpl?: typeof fetch;
	timeoutMs: number;
};

export class SignInRequiredError extends Error {
	constructor(message: string) {
		super(message);
		this.name = "SignInRequiredError";
	}
}

export class TicketUnauthorizedError extends Error {
	constructor(message = "The access token was rejected by the ticket endpoint.") {
		super(message);
		this.name = "TicketUnauthorizedError";
	}
}

export class TicketError extends Error {
	readonly status: number;

	constructor(message: string, status: number) {
		super(message);
		this.name = "TicketError";
		this.status = status;
	}
}

export class AccountBannedError extends Error {
	readonly ban: RiftBan;

	constructor(ban: RiftBan, message: string) {
		super(message);
		this.name = "AccountBannedError";
		this.ban = ban;
	}
}

/**
 * Reads the ban out of a refusal from the token or the ticket endpoint.
 * @param body - The parsed JSON body of the refusal.
 * @returns The error to throw, or null when the refusal is about something else.
 */
export function accountBannedError(body: unknown): AccountBannedError | null {
	if (!body || typeof body !== "object") return null;
	const record = body as Record<string, unknown>;
	if (record.error !== "account_banned") return null;
	const expiresAt = record.expires_at;
	return new AccountBannedError(
		{
			reason: typeof record.reason === "string" ? record.reason.trim() : "",
			expiresAt:
				typeof expiresAt === "number" && Number.isFinite(expiresAt) && expiresAt > 0
					? expiresAt * 1000
					: null,
		},
		typeof record.error_description === "string" && record.error_description
			? record.error_description
			: "This account is banned.",
	);
}

export class ModsRefusedError extends Error {
	readonly refusal: RiftModsRefusal;

	constructor(refusal: RiftModsRefusal) {
		super(refusal.message);
		this.name = "ModsRefusedError";
		this.refusal = refusal;
	}
}

/**
 * Reads a refusal of the player's mods from the ticket endpoint.
 * @param body - The parsed JSON body of the refusal.
 * @returns The error to throw, or null when the refusal is about something else.
 */
function modsRefusedError(body: unknown): ModsRefusedError | null {
	if (!body || typeof body !== "object") return null;
	const record = body as Record<string, unknown>;
	if (record.error !== "mods_required" && record.error !== "mods_not_allowed") return null;
	return new ModsRefusedError({
		kind: record.error === "mods_required" ? "required" : "not-allowed",
		ids: Array.isArray(record.not_allowed)
			? record.not_allowed.filter((id): id is string => typeof id === "string")
			: [],
		message:
			typeof record.error_description === "string" && record.error_description
				? record.error_description
				: "This server does not accept your mods.",
	});
}

export function isLoopbackHost(hostname: string): boolean {
	const host = hostname.replaceAll(/^\[|\]$/g, "").toLowerCase();
	return host === "localhost" || host === "127.0.0.1" || host === "::1";
}

export function isLoopbackHttpUrl(url: URL): boolean {
	return url.protocol === "http:" && isLoopbackHost(url.hostname);
}

export function assertSecureUrl(url: URL, label: string): void {
	if (url.protocol === "https:") return;
	if (isLoopbackHttpUrl(url)) return;
	throw new Error(`${label} must use HTTPS (HTTP is only allowed for loopback addresses).`);
}

function parseAbsoluteHttpUrl(value: unknown, label: string): URL {
	if (typeof value !== "string" || !value.trim()) {
		throw new Error(`Missing ${label} in /.well-known/rift.`);
	}
	let url: URL;
	try {
		url = new URL(value.trim());
	} catch {
		throw new Error(`Invalid ${label} in /.well-known/rift.`);
	}
	if (url.protocol !== "http:" && url.protocol !== "https:") {
		throw new Error(`Invalid ${label} scheme in /.well-known/rift.`);
	}
	return url;
}

function stripTrailingSlash(url: string): string {
	return url.replace(/\/+$/, "");
}

function resolveIconUrl(value: unknown, baseUrl: string): string | undefined {
	if (typeof value !== "string" || !value.trim()) return undefined;
	try {
		const resolved = new URL(value.trim(), `${baseUrl}/`);
		if (resolved.protocol !== "http:" && resolved.protocol !== "https:") return undefined;
		return resolved.href;
	} catch {
		return undefined;
	}
}

export function parseRiftMetadata(json: unknown, baseUrl: string): RiftDiscovery {
	if (!json || typeof json !== "object" || Array.isArray(json)) {
		throw new Error("Invalid /.well-known/rift response.");
	}
	const record = json as Record<string, unknown>;

	const rawAuthTypes = record.auth_types;
	if (!Array.isArray(rawAuthTypes)) {
		throw new TypeError("Missing auth_types in /.well-known/rift.");
	}
	const authTypes = [
		...new Set(
			rawAuthTypes.filter(
				(item): item is RiftAuthType => item === "password" || item === "ticket",
			),
		),
	];

	const discoveryUrl = parseAbsoluteHttpUrl(record.discovery_endpoint, "discovery_endpoint");
	const discoveryEndpoint = stripTrailingSlash(discoveryUrl.href);

	let ticketEndpoint: string | undefined;
	if (typeof record.ticket_endpoint === "string" && record.ticket_endpoint.trim()) {
		const ticketUrl = parseAbsoluteHttpUrl(record.ticket_endpoint, "ticket_endpoint");
		assertSecureUrl(ticketUrl, "ticket_endpoint");
		ticketEndpoint = ticketUrl.href;
	}

	const modsEndpoint =
		typeof record.mods_endpoint === "string" && record.mods_endpoint.trim()
			? parseAbsoluteHttpUrl(record.mods_endpoint, "mods_endpoint").href
			: undefined;

	if (authTypes.includes("ticket") && !ticketEndpoint) {
		throw new Error("Missing ticket_endpoint in /.well-known/rift for ticket authentication.");
	}

	const name =
		typeof record.name === "string" && record.name.trim() ? record.name.trim() : undefined;
	const description =
		typeof record.description === "string" && record.description.trim()
			? record.description.trim()
			: undefined;
	const iconUrl = resolveIconUrl(record.icon, baseUrl);

	return {
		...(name ? { name } : {}),
		...(description ? { description } : {}),
		...(iconUrl ? { iconUrl } : {}),
		authTypes,
		discoveryEndpoint,
		...(ticketEndpoint ? { ticketEndpoint } : {}),
		...(modsEndpoint ? { modsEndpoint } : {}),
	};
}

const SERVER_MOD_ID = /^[a-z0-9][a-z0-9._-]{1,63}$/;
const SERVER_MOD_VERSION = /^[0-9A-Za-z.-]{1,64}$/;

/**
 * Reads the mods a server asks of its players.
 * @param json - The parsed answer of the mods endpoint.
 * @returns The mods, in the order to install them.
 */
export function parseServerMods(json: unknown): ServerMod[] {
	const required = (json as { required?: unknown } | null)?.required;
	if (!Array.isArray(required)) throw new TypeError("The server's list of mods is invalid.");
	return required.map((entry: unknown) => {
		const mod = (entry ?? {}) as Record<string, unknown>;
		const { id, name, version, sha256 } = mod;
		if (
			typeof id !== "string" ||
			!SERVER_MOD_ID.test(id) ||
			typeof version !== "string" ||
			!SERVER_MOD_VERSION.test(version) ||
			typeof sha256 !== "string" ||
			!/^[0-9a-f]{64}$/i.test(sha256)
		) {
			throw new TypeError("The server's list of mods is invalid.");
		}
		return {
			id,
			name: typeof name === "string" && name.trim() ? name.trim() : id,
			version,
			sha256: sha256.toLowerCase(),
		};
	});
}

export async function fetchServerMods(
	modsEndpoint: string,
	fetchImpl: typeof fetch = fetch,
	timeoutMs = REQUEST_TIMEOUT_MS,
): Promise<ServerMod[]> {
	const response = await fetchImpl(modsEndpoint, {
		headers: { Accept: "application/json" },
		signal: AbortSignal.timeout(timeoutMs),
		redirect: "error",
	});
	if (!response.ok) throw new Error(`The server's list of mods: HTTP ${response.status}.`);
	return parseServerMods(await response.json());
}

/**
 * Selects the preferred OpenID login flow in strict priority order:
 * device_code -> authorization_code -> password.
 */
export function selectOidcFlow(
	as: Pick<
		oauth.AuthorizationServer,
		| "grant_types_supported"
		| "device_authorization_endpoint"
		| "authorization_endpoint"
		| "token_endpoint"
	>,
): RiftOidcFlow | null {
	const grants = Array.isArray(as.grant_types_supported)
		? new Set(as.grant_types_supported)
		: null;

	const supportsDevice =
		typeof as.device_authorization_endpoint === "string" &&
		as.device_authorization_endpoint.length > 0 &&
		(grants === null || grants.has(DEVICE_CODE_GRANT));
	if (supportsDevice) return "device_code";

	const supportsAuthCode =
		typeof as.authorization_endpoint === "string" &&
		as.authorization_endpoint.length > 0 &&
		(grants === null || grants.has("authorization_code"));
	if (supportsAuthCode) return "authorization_code";

	const supportsPassword =
		typeof as.token_endpoint === "string" &&
		as.token_endpoint.length > 0 &&
		grants !== null &&
		grants.has("password");
	if (supportsPassword) return "password";

	return null;
}

/** Builds the space-separated scope string from advertised `scopes_supported`. */
export function selectScopes(as: Pick<oauth.AuthorizationServer, "scopes_supported">): string {
	const supported = Array.isArray(as.scopes_supported) ? new Set(as.scopes_supported) : null;
	if (!supported) return "openid profile email offline_access";

	const scopes: string[] = [];
	for (const scope of PREFERRED_SCOPES) {
		if (scope === "openid" || supported.has(scope)) scopes.push(scope);
	}
	return scopes.join(" ");
}

function requestOptions<M, B = undefined>(
	ctx: Pick<OAuthContext, "allowInsecure" | "fetchImpl" | "timeoutMs">,
	signal?: AbortSignal,
): oauth.HttpRequestOptions<M, B> {
	const combinedSignal = signal
		? () => AbortSignal.any([signal, AbortSignal.timeout(ctx.timeoutMs)])
		: () => AbortSignal.timeout(ctx.timeoutMs);
	return {
		signal: combinedSignal,
		...(ctx.allowInsecure ? { [oauth.allowInsecureRequests]: true } : {}),
		...(ctx.fetchImpl
			? {
					[oauth.customFetch]: (url: string, options: oauth.CustomFetchOptions<M, B>) =>
						ctx.fetchImpl!(url, options as RequestInit),
				}
			: {}),
	};
}

export interface DiscoverOidcOptions {
	clientId?: string;
	fetchImpl?: typeof fetch;
	timeoutMs?: number;
}

export async function discoverOidc(
	serverUrl: string,
	options: DiscoverOidcOptions = {},
): Promise<OAuthContext> {
	const issuerUrl = new URL(serverUrl);
	assertSecureUrl(issuerUrl, "OpenID server URL");
	const clientId = options.clientId ?? DEFAULT_CLIENT_ID;
	const allowInsecure = isLoopbackHttpUrl(issuerUrl);
	const timeoutMs = options.timeoutMs ?? REQUEST_TIMEOUT_MS;

	const discoveryResponse = await oauth.discoveryRequest(issuerUrl, {
		algorithm: "oidc",
		...requestOptions<"GET">({ allowInsecure, fetchImpl: options.fetchImpl, timeoutMs }),
	});
	const as = await oauth.processDiscoveryResponse(issuerUrl, discoveryResponse);
	const preferredFlow = selectOidcFlow(as);
	const grantTypes = Array.isArray(as.grant_types_supported) ? [...as.grant_types_supported] : [];
	const scopes = selectScopes(as).split(" ");

	return {
		as,
		client: { client_id: clientId },
		clientAuth: oauth.None(),
		allowInsecure,
		fetchImpl: options.fetchImpl,
		timeoutMs,
		metadata: {
			issuer: as.issuer,
			clientId,
			grantTypes,
			scopes,
			preferredFlow,
		},
	};
}

export interface PkceAuthorizationRequest {
	authorizationUrl: string;
	redirectUri: string;
	codeVerifier: string;
	state: string;
	nonce: string;
}

export async function buildPkceAuthorizationRequest(
	ctx: OAuthContext,
	redirectUri: string,
	scope: string,
): Promise<PkceAuthorizationRequest> {
	if (!ctx.as.authorization_endpoint) {
		throw new Error("The OpenID provider does not advertise an authorization_endpoint.");
	}
	const codeVerifier = oauth.generateRandomCodeVerifier();
	const codeChallenge = await oauth.calculatePKCECodeChallenge(codeVerifier);
	const state = oauth.generateRandomState();
	const nonce = oauth.generateRandomNonce();

	const authorizationUrl = new URL(ctx.as.authorization_endpoint);
	authorizationUrl.searchParams.set("response_type", "code");
	authorizationUrl.searchParams.set("client_id", ctx.client.client_id);
	authorizationUrl.searchParams.set("redirect_uri", redirectUri);
	authorizationUrl.searchParams.set("scope", scope);
	authorizationUrl.searchParams.set("state", state);
	authorizationUrl.searchParams.set("nonce", nonce);
	authorizationUrl.searchParams.set("code_challenge", codeChallenge);
	authorizationUrl.searchParams.set("code_challenge_method", "S256");

	return {
		authorizationUrl: authorizationUrl.href,
		redirectUri,
		codeVerifier,
		state,
		nonce,
	};
}

export async function initiateDeviceFlow(ctx: OAuthContext, scope: string) {
	const response = await oauth.deviceAuthorizationRequest(
		ctx.as,
		ctx.client,
		ctx.clientAuth,
		{ scope },
		requestOptions<"POST", URLSearchParams>(ctx),
	);
	const result = await oauth.processDeviceAuthorizationResponse(ctx.as, ctx.client, response);
	return {
		raw: result,
		verificationUri: result.verification_uri,
		verificationUriComplete: result.verification_uri_complete,
		userCode: result.user_code,
		expiresIn: result.expires_in,
		interval: result.interval ?? 5,
	};
}

function sleep(ms: number, signal?: AbortSignal): Promise<void> {
	return new Promise((resolve, reject) => {
		if (signal?.aborted) {
			reject(new Error("Sign-in was cancelled."));
			return;
		}
		const timer = setTimeout(() => {
			signal?.removeEventListener("abort", onAbort);
			resolve();
		}, ms);
		timer.unref?.();
		const onAbort = () => {
			clearTimeout(timer);
			reject(new Error("Sign-in was cancelled."));
		};
		signal?.addEventListener("abort", onAbort, { once: true });
	});
}

export async function pollDeviceFlow(
	ctx: OAuthContext,
	deviceResponse: oauth.DeviceAuthorizationResponse,
	signal?: AbortSignal,
	slowDownSeconds = 5,
): Promise<oauth.TokenEndpointResponse> {
	const deadline = Date.now() + deviceResponse.expires_in * 1000;
	let intervalSeconds = deviceResponse.interval ?? 5;

	while (true) {
		if (signal?.aborted) {
			throw new Error("Sign-in was cancelled.");
		}
		if (Date.now() >= deadline) {
			throw new Error("The sign-in code expired. Try again.");
		}

		await sleep(intervalSeconds * 1000, signal);

		const response = await oauth.deviceCodeGrantRequest(
			ctx.as,
			ctx.client,
			ctx.clientAuth,
			deviceResponse.device_code,
			requestOptions<"POST", URLSearchParams>(ctx, signal),
		);

		try {
			return await oauth.processDeviceCodeResponse(ctx.as, ctx.client, response);
		} catch (error) {
			if (error instanceof oauth.ResponseBodyError) {
				if (error.error === "authorization_pending") {
					continue;
				}
				if (error.error === "slow_down") {
					intervalSeconds += slowDownSeconds;
					continue;
				}
			}
			throw error;
		}
	}
}

export async function completeAuthCodeFlow(
	ctx: OAuthContext,
	callbackUrl: URL,
	pkce: Pick<PkceAuthorizationRequest, "redirectUri" | "codeVerifier" | "state" | "nonce">,
	signal?: AbortSignal,
): Promise<oauth.TokenEndpointResponse> {
	const params = oauth.validateAuthResponse(ctx.as, ctx.client, callbackUrl, pkce.state);
	const response = await oauth.authorizationCodeGrantRequest(
		ctx.as,
		ctx.client,
		ctx.clientAuth,
		params,
		pkce.redirectUri,
		pkce.codeVerifier,
		requestOptions<"POST", URLSearchParams>(ctx, signal),
	);
	return oauth.processAuthorizationCodeResponse(ctx.as, ctx.client, response, {
		expectedNonce: pkce.nonce,
		requireIdToken: true,
	});
}

export async function performPasswordFlow(
	ctx: OAuthContext,
	username: string,
	password: string,
	scope: string,
): Promise<oauth.TokenEndpointResponse> {
	const response = await oauth.genericTokenEndpointRequest(
		ctx.as,
		ctx.client,
		ctx.clientAuth,
		"password",
		{ username, password, scope },
		requestOptions<"POST", URLSearchParams>(ctx),
	);
	return oauth.processGenericTokenEndpointResponse(ctx.as, ctx.client, response);
}

export async function performRefreshGrant(
	ctx: OAuthContext,
	refreshToken: string,
): Promise<oauth.TokenEndpointResponse> {
	const response = await oauth.refreshTokenGrantRequest(
		ctx.as,
		ctx.client,
		ctx.clientAuth,
		refreshToken,
		requestOptions<"POST", URLSearchParams>(ctx),
	);
	return oauth.processRefreshTokenResponse(ctx.as, ctx.client, response);
}

export async function performTokenRevocation(ctx: OAuthContext, token: string): Promise<void> {
	if (!ctx.as.revocation_endpoint) return;
	const response = await oauth.revocationRequest(
		ctx.as,
		ctx.client,
		ctx.clientAuth,
		token,
		requestOptions<"POST", URLSearchParams>(ctx),
	);
	await oauth.processRevocationResponse(response);
}

export function isInvalidGrantError(error: unknown): boolean {
	if (error instanceof oauth.ResponseBodyError) {
		return error.error === "invalid_grant" || error.error === "invalid_token";
	}
	return false;
}

export function describeOidcError(error: unknown, fallback: string): string {
	if (error instanceof oauth.AuthorizationResponseError) {
		return error.error_description ?? `${fallback} (${error.error}).`;
	}
	if (error instanceof oauth.ResponseBodyError) {
		if (error.error_description) return error.error_description;
		if (error.error === "access_denied") return "Sign-in was denied.";
		if (error.error === "expired_token") return "The sign-in code expired. Try again.";
		if (error.error === "invalid_grant") {
			return "The credentials or session are invalid or expired.";
		}
		return `${fallback} (${error.error}).`;
	}
	if (error instanceof DOMException && error.name === "AbortError") {
		return "Sign-in was cancelled.";
	}
	if (error instanceof Error && error.message) return error.message;
	return fallback;
}

export type ResolvedIdentity = {
	accountId: string;
	displayName: string;
};

export async function resolveAccountIdentity(
	ctx: OAuthContext,
	tokens: oauth.TokenEndpointResponse,
): Promise<ResolvedIdentity> {
	const claims = oauth.getValidatedIdTokenClaims(tokens);
	let accountId = typeof claims?.sub === "string" && claims.sub ? claims.sub : undefined;
	let displayName =
		(typeof claims?.preferred_username === "string" && claims.preferred_username) ||
		(typeof claims?.name === "string" && claims.name) ||
		(typeof claims?.email === "string" && claims.email) ||
		undefined;

	if (ctx.as.userinfo_endpoint && tokens.access_token) {
		try {
			const response = await oauth.userInfoRequest(
				ctx.as,
				ctx.client,
				tokens.access_token,
				requestOptions<"GET">(ctx),
			);
			const userInfo = await oauth.processUserInfoResponse(
				ctx.as,
				ctx.client,
				accountId ?? oauth.skipSubjectCheck,
				response,
			);
			if (!accountId && typeof userInfo.sub === "string" && userInfo.sub) {
				accountId = userInfo.sub;
			}
			displayName =
				(typeof userInfo.preferred_username === "string" && userInfo.preferred_username) ||
				(typeof userInfo.name === "string" && userInfo.name) ||
				(typeof userInfo.email === "string" && userInfo.email) ||
				displayName;
		} catch {
			// Fall back to ID token claims when userinfo is unavailable or missing scopes.
		}
	}

	if (!accountId) {
		throw new Error("The identity provider did not return an account subject (sub).");
	}
	return {
		accountId,
		displayName: displayName ?? accountId,
	};
}

export async function exchangeTicket(
	ticketEndpoint: string,
	accessToken: string,
	mods?: EnabledMod[],
	fetchImpl: typeof fetch = fetch,
	timeoutMs = REQUEST_TIMEOUT_MS,
): Promise<{ ticket: string; expiresIn: number }> {
	const url = new URL(ticketEndpoint);
	assertSecureUrl(url, "ticket_endpoint");
	const allowInsecure = isLoopbackHttpUrl(url);

	let response: Response;
	try {
		response = await oauth.protectedResourceRequest(
			accessToken,
			"POST",
			url,
			new Headers({
				Accept: "application/json",
				...(mods ? { "Content-Type": "application/json" } : {}),
			}),
			mods ? JSON.stringify({ mods }) : undefined,
			{
				signal: AbortSignal.timeout(timeoutMs),
				...(allowInsecure ? { [oauth.allowInsecureRequests]: true } : {}),
				[oauth.customFetch]: (resource, options) =>
					fetchImpl(resource, { ...(options as RequestInit), redirect: "error" }),
			},
		);
	} catch (error) {
		if (error instanceof oauth.WWWAuthenticateChallengeError) {
			if (error.response.status === 401) {
				throw new TicketUnauthorizedError();
			}
			throw new TicketError(
				`Ticket request failed: HTTP ${error.response.status}.`,
				error.response.status,
			);
		}
		const detail = error instanceof Error ? error.message : String(error);
		throw new Error(`Could not reach ticket endpoint: ${detail}`);
	}

	if (response.status === 401) {
		throw new TicketUnauthorizedError();
	}
	if (!response.ok) {
		let reason = `HTTP ${response.status}`;
		let refused: AccountBannedError | ModsRefusedError | null = null;
		try {
			const body = (await response.json()) as {
				error?: unknown;
				error_description?: unknown;
			};
			refused = accountBannedError(body) ?? modsRefusedError(body);
			if (typeof body.error_description === "string" && body.error_description) {
				reason = `${body.error_description} (HTTP ${response.status})`;
			} else if (typeof body.error === "string" && body.error) {
				reason = `${body.error} (HTTP ${response.status})`;
			}
		} catch {
			/* ignore non-JSON error body */
		}
		if (refused) throw refused;
		throw new TicketError(`Ticket request failed: ${reason}.`, response.status);
	}

	let payload: unknown;
	try {
		payload = await response.json();
	} catch {
		throw new TicketError("Ticket endpoint returned invalid JSON.", response.status);
	}
	if (!payload || typeof payload !== "object") {
		throw new TicketError("Ticket endpoint returned an invalid response.", response.status);
	}
	const record = payload as { ticket?: unknown; expires_in?: unknown };
	if (typeof record.ticket !== "string" || !record.ticket) {
		throw new TicketError(
			"Ticket endpoint response did not include a ticket.",
			response.status,
		);
	}
	const expiresIn =
		typeof record.expires_in === "number" && Number.isFinite(record.expires_in)
			? record.expires_in
			: 120;
	return { ticket: record.ticket, expiresIn };
}

function callbackHtml(title: string, message: string): string {
	const escape = (value: string) =>
		value
			.replaceAll("&", "&amp;")
			.replaceAll("<", "&lt;")
			.replaceAll(">", "&gt;")
			.replaceAll('"', "&quot;");
	return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>${escape(title)}</title>
<style>
  body { font-family: system-ui, sans-serif; display: grid; place-items: center; min-height: 100vh; margin: 0; background: #14171d; color: #e6ebf2; }
  main { max-width: 28rem; padding: 2rem; border-radius: 0.75rem; background: #1d222b; text-align: center; }
  h1 { font-size: 1.25rem; margin: 0 0 0.5rem; }
  p { margin: 0; color: #a7b1c2; font-size: 0.95rem; }
</style>
</head>
<body><main><h1>${escape(title)}</h1><p>${escape(message)}</p></main></body>
</html>`;
}

export interface LoopbackCallbackServer {
	redirectUri: string;
	waitForCallback: () => Promise<URL>;
	close: () => Promise<void>;
}

/**
 * Opens an ephemeral RFC 8252 loopback HTTP listener on 127.0.0.1 for the
 * authorization code redirect callback.
 */
export async function createLoopbackCallbackServer(
	options: {
		signal?: AbortSignal;
		timeoutMs?: number;
		path?: string;
	} = {},
): Promise<LoopbackCallbackServer> {
	const callbackPath = options.path ?? LOOPBACK_CALLBACK_PATH;
	const timeoutMs = options.timeoutMs ?? DEFAULT_CALLBACK_TIMEOUT_MS;

	let settled = false;
	let resolveCallback!: (url: URL) => void;
	let rejectCallback!: (error: Error) => void;
	const callbackPromise = new Promise<URL>((resolve, reject) => {
		resolveCallback = resolve;
		rejectCallback = reject;
	});

	let redirectUri = "";
	const server = http.createServer((req, res) => {
		const rawUrl = req.url ?? "/";
		const requestUrl = new URL(rawUrl, redirectUri || "http://127.0.0.1");
		if (requestUrl.pathname !== callbackPath) {
			res.writeHead(404, { "Content-Type": "text/plain; charset=utf-8" });
			res.end("Not found");
			return;
		}
		if (settled) {
			res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
			res.end(callbackHtml("Already handled", "You can close this window."));
			return;
		}
		settled = true;
		const hasError = requestUrl.searchParams.has("error");
		res.writeHead(hasError ? 400 : 200, {
			"Content-Type": "text/html; charset=utf-8",
			"Cache-Control": "no-store",
		});
		res.end(
			hasError
				? callbackHtml("Sign-in failed", "Return to Tempest Launcher for details.")
				: callbackHtml(
						"Signed in",
						"You can close this tab and return to Tempest Launcher.",
					),
		);
		resolveCallback(requestUrl);
	});

	const close = () =>
		new Promise<void>((resolve) => {
			if (!server.listening) {
				resolve();
				return;
			}
			server.close(() => resolve());
		});

	const timer = setTimeout(() => {
		if (settled) return;
		settled = true;
		rejectCallback(new Error("Sign-in timed out. Try again."));
		void close();
	}, timeoutMs);
	timer.unref?.();

	const onAbort = () => {
		if (settled) return;
		settled = true;
		rejectCallback(new Error("Sign-in was cancelled."));
		void close();
	};
	if (options.signal?.aborted) {
		clearTimeout(timer);
		throw new Error("Sign-in was cancelled.");
	}
	options.signal?.addEventListener("abort", onAbort, { once: true });

	await new Promise<void>((resolve, reject) => {
		server.once("error", reject);
		server.listen(0, "127.0.0.1", () => {
			server.removeListener("error", reject);
			resolve();
		});
	});

	const port = (server.address() as AddressInfo).port;
	redirectUri = `http://127.0.0.1:${port}${callbackPath}`;

	const waitForCallback = () =>
		callbackPromise.finally(async () => {
			clearTimeout(timer);
			options.signal?.removeEventListener("abort", onAbort);
			await close();
		});

	return {
		redirectUri,
		waitForCallback,
		close: async () => {
			clearTimeout(timer);
			options.signal?.removeEventListener("abort", onAbort);
			await close();
		},
	};
}
