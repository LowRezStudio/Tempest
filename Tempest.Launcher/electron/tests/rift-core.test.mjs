// oxlint-disable import/no-relative-parent-imports, typescript/no-floating-promises
import assert from "node:assert/strict";
import crypto from "node:crypto";
import http from "node:http";
import { describe, it } from "node:test";
import {
	DEVICE_CODE_GRANT,
	AccountBannedError,
	ModsRefusedError,
	TicketError,
	TicketUnauthorizedError,
	buildPkceAuthorizationRequest,
	completeAuthCodeFlow,
	computeTokenRefreshDelayMs,
	createLoopbackCallbackServer,
	discoverOidc,
	accountBannedError,
	exchangeTicket,
	fetchServerMods,
	initiateDeviceFlow,
	parseRiftMetadata,
	parseServerMods,
	performPasswordFlow,
	performRefreshGrant,
	performTokenRevocation,
	pollDeviceFlow,
	resolveAccountIdentity,
	selectOidcFlow,
	selectScopes,
} from "../dist/rift-core.js";

const bannedBody = {
	error: "account_banned",
	error_description: "Your account is suspended.",
	reason: "Abusive chat",
	expires_at: 1_798_070_400,
};

function base64Url(input) {
	return Buffer.from(input).toString("base64url");
}

function createRsaSigner() {
	const { publicKey, privateKey } = crypto.generateKeyPairSync("rsa", { modulusLength: 2048 });
	const publicJwk = {
		...publicKey.export({ format: "jwk" }),
		kid: "test-key-1",
		use: "sig",
		alg: "RS256",
	};
	const signJwt = (payload) => {
		const header = { alg: "RS256", typ: "JWT", kid: "test-key-1" };
		const signingInput = `${base64Url(JSON.stringify(header))}.${base64Url(JSON.stringify(payload))}`;
		const signature = crypto.sign("RSA-SHA256", Buffer.from(signingInput), privateKey);
		return `${signingInput}.${signature.toString("base64url")}`;
	};
	return { jwks: { keys: [publicJwk] }, signJwt };
}

async function readFormBody(req) {
	const chunks = [];
	for await (const chunk of req) chunks.push(chunk);
	return new URLSearchParams(Buffer.concat(chunks).toString("utf8"));
}

async function withMockOidcServer({ grantTypes, deviceEndpoint = true, authEndpoint = true }, fn) {
	const signer = createRsaSigner();
	let baseUrl = "";
	let devicePolls = 0;
	const revokedTokens = [];
	let lastAuthParams = null;
	let lastPasswordParams = null;
	let lastRefreshToken = null;
	let lastTicketAuth = null;
	let expectedCodeChallenge = null;
	let issuedNonce = null;

	const server = http.createServer(async (req, res) => {
		const url = new URL(req.url ?? "/", baseUrl);
		const sendJson = (status, body) => {
			res.writeHead(status, { "Content-Type": "application/json" });
			res.end(JSON.stringify(body));
		};

		if (url.pathname === "/.well-known/rift") {
			return sendJson(200, {
				name: "Mock Rift",
				description: "Local test server",
				icon: "/icon.png",
				auth_types: ["password", "ticket"],
				discovery_endpoint: `${baseUrl}/Discovery`,
				ticket_endpoint: `${baseUrl}/ticket`,
			});
		}

		if (url.pathname === "/.well-known/openid-configuration") {
			return sendJson(200, {
				issuer: baseUrl,
				...(authEndpoint ? { authorization_endpoint: `${baseUrl}/authorize` } : {}),
				...(deviceEndpoint ? { device_authorization_endpoint: `${baseUrl}/device` } : {}),
				token_endpoint: `${baseUrl}/token`,
				userinfo_endpoint: `${baseUrl}/userinfo`,
				revocation_endpoint: `${baseUrl}/revoke`,
				jwks_uri: `${baseUrl}/jwks`,
				grant_types_supported: grantTypes,
				response_types_supported: ["code"],
				scopes_supported: ["openid", "profile", "email", "ticket", "offline_access"],
				id_token_signing_alg_values_supported: ["RS256"],
				code_challenge_methods_supported: ["S256"],
				authorization_response_iss_parameter_supported: true,
			});
		}

		if (url.pathname === "/jwks") {
			return sendJson(200, signer.jwks);
		}

		if (url.pathname === "/device" && req.method === "POST") {
			const form = await readFormBody(req);
			assert.equal(form.get("client_id"), "rift-launcher");
			return sendJson(200, {
				device_code: "dev-code-123",
				user_code: "ABCD-EFGH",
				verification_uri: `${baseUrl}/activate`,
				verification_uri_complete: `${baseUrl}/activate?user_code=ABCD-EFGH`,
				expires_in: 60,
				interval: 1,
			});
		}

		if (url.pathname === "/authorize" && req.method === "GET") {
			lastAuthParams = url.searchParams;
			expectedCodeChallenge = url.searchParams.get("code_challenge");
			issuedNonce = url.searchParams.get("nonce");
			const redirect = new URL(url.searchParams.get("redirect_uri"));
			redirect.searchParams.set("code", "auth-code-xyz");
			redirect.searchParams.set("state", url.searchParams.get("state"));
			redirect.searchParams.set("iss", baseUrl);
			res.writeHead(302, { Location: redirect.href });
			res.end();
			return;
		}

		if (url.pathname === "/token" && req.method === "POST") {
			const form = await readFormBody(req);
			assert.equal(form.get("client_id"), "rift-launcher");
			const grantType = form.get("grant_type");
			const now = Math.floor(Date.now() / 1000);
			const makeTokens = (refresh = "refresh-1") => ({
				access_token: "access-token-secret",
				token_type: "Bearer",
				expires_in: 1800,
				refresh_token: refresh,
				id_token: signer.signJwt({
					iss: baseUrl,
					sub: "user-42",
					aud: "rift-launcher",
					iat: now,
					exp: now + 1800,
					preferred_username: "MockPlayer",
					...(grantType === "authorization_code" && issuedNonce
						? { nonce: issuedNonce }
						: {}),
				}),
			});

			if (grantType === DEVICE_CODE_GRANT) {
				devicePolls++;
				if (devicePolls === 1) return sendJson(400, { error: "authorization_pending" });
				if (devicePolls === 2) return sendJson(400, { error: "slow_down" });
				return sendJson(200, makeTokens("refresh-device"));
			}

			if (grantType === "authorization_code") {
				const verifier = form.get("code_verifier");
				const actualChallenge = crypto
					.createHash("sha256")
					.update(verifier)
					.digest("base64url");
				assert.equal(actualChallenge, expectedCodeChallenge);
				assert.equal(form.get("code"), "auth-code-xyz");
				return sendJson(200, makeTokens("refresh-authcode"));
			}

			if (grantType === "password") {
				lastPasswordParams = form;
				if (form.get("username") !== "alice" || form.get("password") !== "hunter2") {
					return sendJson(400, { error: "invalid_grant" });
				}
				return sendJson(200, makeTokens("refresh-password"));
			}

			if (grantType === "refresh_token") {
				lastRefreshToken = form.get("refresh_token");
				if (lastRefreshToken === "refresh-banned") return sendJson(400, bannedBody);
				return sendJson(200, makeTokens("refresh-rotated"));
			}

			return sendJson(400, { error: "unsupported_grant_type" });
		}

		if (url.pathname === "/userinfo" && req.method === "GET") {
			assert.equal(req.headers.authorization, "Bearer access-token-secret");
			return sendJson(200, {
				sub: "user-42",
				preferred_username: "MockPlayer",
			});
		}

		if (url.pathname === "/revoke" && req.method === "POST") {
			const form = await readFormBody(req);
			revokedTokens.push(form.get("token"));
			res.writeHead(200);
			res.end();
			return;
		}

		if (url.pathname === "/banned-ticket" && req.method === "POST") {
			return sendJson(403, bannedBody);
		}

		if (url.pathname === "/mods") {
			return sendJson(200, {
				repository: "https://mods.example.com",
				required: [{ id: "frozen-gate", version: "2.3.0", sha256: "AB".repeat(32) }],
			});
		}

		if (url.pathname === "/modded-ticket" && req.method === "POST") {
			const chunks = [];
			for await (const chunk of req) chunks.push(chunk);
			const { mods } = JSON.parse(Buffer.concat(chunks).toString("utf8"));
			if (req.headers["content-type"] !== "application/json") return sendJson(400, {});
			if (mods.length === 0) {
				return sendJson(403, {
					error: "mods_required",
					error_description: "This server needs these mods: Frozen Gate 2.3.0.",
				});
			}
			if (mods.some((mod) => mod.id === "wallhack")) {
				return sendJson(403, { error: "mods_not_allowed", not_allowed: ["wallhack", 3] });
			}
			return sendJson(200, { ticket: "one-time-ticket-secret", expires_in: 120 });
		}

		if (url.pathname === "/ticket" && req.method === "POST") {
			lastTicketAuth = req.headers.authorization;
			if (req.headers.authorization !== "Bearer access-token-secret") {
				res.writeHead(401, {
					"Content-Type": "application/json",
					"WWW-Authenticate":
						'Bearer error="invalid_token", error_description="The specified token is invalid."',
				});
				res.end(JSON.stringify({ error: "invalid_token" }));
				return;
			}
			return sendJson(200, { ticket: "one-time-ticket-secret", expires_in: 120 });
		}

		res.writeHead(404);
		res.end();
	});

	await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
	baseUrl = `http://127.0.0.1:${server.address().port}`;
	try {
		await fn({
			baseUrl,
			state: () => ({
				devicePolls,
				revokedTokens,
				lastAuthParams,
				lastPasswordParams,
				lastRefreshToken,
				lastTicketAuth,
			}),
		});
	} finally {
		await new Promise((resolve) => server.close(resolve));
	}
}

describe("parseRiftMetadata", () => {
	it("parses valid metadata and resolves relative icon URLs", () => {
		const parsed = parseRiftMetadata(
			{
				name: "Rift",
				description: "Official server",
				icon: "/img/rift.png",
				auth_types: ["password", "ticket", "ticket"],
				discovery_endpoint: "https://rift.example.com/Discovery/",
				ticket_endpoint: "https://rift.example.com/account/v1/ticket",
			},
			"https://rift.example.com",
		);
		assert.deepEqual(parsed, {
			name: "Rift",
			description: "Official server",
			iconUrl: "https://rift.example.com/img/rift.png",
			authTypes: ["password", "ticket"],
			discoveryEndpoint: "https://rift.example.com/Discovery",
			ticketEndpoint: "https://rift.example.com/account/v1/ticket",
		});
	});

	it("reads the mods endpoint and refuses malformed mods", () => {
		const parsed = parseRiftMetadata(
			{
				auth_types: ["password"],
				discovery_endpoint: "https://rift.example.com/Discovery",
				mods_endpoint: "https://rift.example.com/api/mods",
			},
			"https://rift.example.com",
		);
		assert.equal(parsed.modsEndpoint, "https://rift.example.com/api/mods");
		const mod = { id: "frozen-gate", version: "2.3.0", sha256: "ab".repeat(32) };
		assert.throws(() => parseServerMods({}));
		assert.throws(() => parseServerMods({ required: [{ ...mod, id: "../evil" }] }));
		assert.throws(() => parseServerMods({ required: [{ ...mod, version: "1/../2" }] }));
		assert.throws(() => parseServerMods({ required: [{ ...mod, sha256: "" }] }));
	});

	it("rejects insecure non-loopback ticket endpoints", () => {
		assert.throws(() =>
			parseRiftMetadata(
				{
					auth_types: ["ticket"],
					discovery_endpoint: "http://example.com/Discovery",
					ticket_endpoint: "http://example.com/ticket",
				},
				"http://example.com",
			),
		);
	});

	it("allows loopback HTTP ticket endpoints for local development", () => {
		const parsed = parseRiftMetadata(
			{
				auth_types: ["ticket"],
				discovery_endpoint: "http://127.0.0.1:8080/Discovery",
				ticket_endpoint: "http://127.0.0.1:8080/ticket",
			},
			"http://127.0.0.1:8080",
		);
		assert.equal(parsed.ticketEndpoint, "http://127.0.0.1:8080/ticket");
	});

	it("rejects ticket auth when ticket_endpoint is missing", () => {
		assert.throws(() =>
			parseRiftMetadata(
				{
					auth_types: ["ticket"],
					discovery_endpoint: "https://example.com/Discovery",
				},
				"https://example.com",
			),
		);
	});
});

describe("selectOidcFlow priority order", () => {
	const endpoints = {
		device_authorization_endpoint: "https://example.com/device",
		authorization_endpoint: "https://example.com/authorize",
		token_endpoint: "https://example.com/token",
	};

	it("prefers device_code when all flows are supported", () => {
		assert.equal(
			selectOidcFlow({
				...endpoints,
				grant_types_supported: ["password", "authorization_code", DEVICE_CODE_GRANT],
			}),
			"device_code",
		);
	});

	it("falls back to authorization_code when device_code is unsupported", () => {
		assert.equal(
			selectOidcFlow({
				...endpoints,
				grant_types_supported: ["password", "authorization_code"],
			}),
			"authorization_code",
		);
	});

	it("falls back to password when only password is supported", () => {
		assert.equal(
			selectOidcFlow({
				...endpoints,
				grant_types_supported: ["password", "refresh_token"],
			}),
			"password",
		);
	});

	it("returns null when no supported grant type is advertised", () => {
		assert.equal(
			selectOidcFlow({
				...endpoints,
				grant_types_supported: ["client_credentials"],
			}),
			null,
		);
	});

	it("builds scopes from scopes_supported while preserving openid", () => {
		assert.equal(
			selectScopes({ scopes_supported: ["ticket", "profile", "admin"] }),
			"openid profile ticket",
		);
	});

	it("computes proactive refresh delays before token expiration", () => {
		assert.equal(computeTokenRefreshDelayMs(1800), 1740 * 1000);
		assert.equal(computeTokenRefreshDelayMs(60), 48 * 1000);
		assert.equal(computeTokenRefreshDelayMs(0), 0);
	});
});

describe("oauth4webapi flows", () => {
	it("completes device code flow with pending and slow_down handling", async () => {
		await withMockOidcServer(
			{ grantTypes: [DEVICE_CODE_GRANT, "authorization_code", "password", "refresh_token"] },
			async ({ baseUrl, state }) => {
				const ctx = await discoverOidc(baseUrl);
				assert.equal(ctx.metadata.preferredFlow, "device_code");

				const device = await initiateDeviceFlow(ctx, ctx.metadata.scopes.join(" "));
				assert.equal(device.userCode, "ABCD-EFGH");

				// Speed up mock polling intervals without changing production defaults.
				device.raw.interval = 0.01;
				const tokens = await pollDeviceFlow(ctx, device.raw, undefined, 0.01);
				assert.equal(state().devicePolls, 3);
				assert.equal(tokens.refresh_token, "refresh-device");

				const identity = await resolveAccountIdentity(ctx, tokens);
				assert.deepEqual(identity, { accountId: "user-42", displayName: "MockPlayer" });
			},
		);
	});

	it("completes authorization code + PKCE + refresh + ticket + revocation flow", async () => {
		await withMockOidcServer(
			{ grantTypes: ["authorization_code", "refresh_token"], deviceEndpoint: false },
			async ({ baseUrl, state }) => {
				const ctx = await discoverOidc(baseUrl);
				assert.equal(ctx.metadata.preferredFlow, "authorization_code");

				const loopback = await createLoopbackCallbackServer({ timeoutMs: 5000 });
				const pkce = await buildPkceAuthorizationRequest(
					ctx,
					loopback.redirectUri,
					ctx.metadata.scopes.join(" "),
				);

				const authResponse = await fetch(pkce.authorizationUrl, { redirect: "manual" });
				assert.equal(authResponse.status, 302);
				const callbackHit = await fetch(authResponse.headers.get("location"));
				assert.equal(callbackHit.status, 200);

				const callbackUrl = await loopback.waitForCallback();
				const tokens = await completeAuthCodeFlow(ctx, callbackUrl, pkce);
				assert.equal(tokens.refresh_token, "refresh-authcode");

				const refreshed = await performRefreshGrant(ctx, tokens.refresh_token);
				assert.equal(state().lastRefreshToken, "refresh-authcode");
				assert.equal(refreshed.refresh_token, "refresh-rotated");

				const ticket = await exchangeTicket(`${baseUrl}/ticket`, refreshed.access_token);
				assert.equal(state().lastTicketAuth, "Bearer access-token-secret");
				assert.deepEqual(ticket, { ticket: "one-time-ticket-secret", expiresIn: 120 });

				await performTokenRevocation(ctx, refreshed.refresh_token);
				assert.deepEqual(state().revokedTokens, ["refresh-rotated"]);
			},
		);
	});

	it("reports the player's mods with the ticket request", async () => {
		await withMockOidcServer(
			{ grantTypes: ["authorization_code"], deviceEndpoint: false },
			async ({ baseUrl }) => {
				const ask = (mods) => exchangeTicket(`${baseUrl}/modded-ticket`, "token", mods);
				const refused = (expected) => (err) => {
					assert.ok(err instanceof ModsRefusedError);
					assert.deepEqual(err.refusal, expected);
					return true;
				};
				const mod = { id: "frozen-gate", version: "2.3.0", sha256: "ab".repeat(32) };
				assert.equal((await ask([mod])).ticket, "one-time-ticket-secret");
				await assert.rejects(
					() => ask([]),
					refused({
						kind: "required",
						ids: [],
						message: "This server needs these mods: Frozen Gate 2.3.0.",
					}),
				);
				await assert.rejects(
					() => ask([mod, { id: "wallhack", version: "1.0.0" }]),
					refused({
						kind: "not-allowed",
						ids: ["wallhack"],
						message: "This server does not accept your mods.",
					}),
				);
				assert.deepEqual(await fetchServerMods(`${baseUrl}/mods`), [
					{ ...mod, name: "frozen-gate" },
				]);
			},
		);
	});

	it("reports a ban instead of a ticket", async () => {
		await withMockOidcServer(
			{ grantTypes: ["authorization_code"], deviceEndpoint: false },
			async ({ baseUrl }) => {
				await assert.rejects(
					() => exchangeTicket(`${baseUrl}/banned-ticket`, "access-token-secret"),
					(err) => {
						assert.ok(err instanceof AccountBannedError);
						assert.deepEqual(err.ban, {
							reason: "Abusive chat",
							expiresAt: 1_798_070_400_000,
						});
						return true;
					},
				);
				const ctx = await discoverOidc(baseUrl);
				await assert.rejects(
					() => performRefreshGrant(ctx, "refresh-banned"),
					(err) => accountBannedError(err.cause)?.ban.reason === "Abusive chat",
				);
			},
		);
		assert.equal(accountBannedError({ error: "invalid_grant" }), null);
		assert.deepEqual(accountBannedError({ error: "account_banned", expires_at: 0 }).ban, {
			reason: "",
			expiresAt: null,
		});
	});

	it("rejects mismatched state during authorization code callback", async () => {
		await withMockOidcServer(
			{ grantTypes: ["authorization_code"], deviceEndpoint: false },
			async ({ baseUrl }) => {
				const ctx = await discoverOidc(baseUrl);
				const pkce = await buildPkceAuthorizationRequest(
					ctx,
					"http://127.0.0.1:12345/callback",
					"openid",
				);
				const tampered = new URL(
					`http://127.0.0.1:12345/callback?code=abc&state=wrong&iss=${encodeURIComponent(baseUrl)}`,
				);
				await assert.rejects(() => completeAuthCodeFlow(ctx, tampered, pkce));
			},
		);
	});

	it("completes password flow when neither device_code nor authorization_code is supported", async () => {
		await withMockOidcServer(
			{
				grantTypes: ["password", "refresh_token"],
				deviceEndpoint: false,
				authEndpoint: false,
			},
			async ({ baseUrl, state }) => {
				const ctx = await discoverOidc(baseUrl);
				assert.equal(ctx.metadata.preferredFlow, "password");

				const tokens = await performPasswordFlow(
					ctx,
					"alice",
					"hunter2",
					ctx.metadata.scopes.join(" "),
				);
				assert.equal(tokens.refresh_token, "refresh-password");
				assert.equal(state().lastPasswordParams.get("username"), "alice");

				await assert.rejects(() => performPasswordFlow(ctx, "alice", "wrong", "openid"));
			},
		);
	});

	it("throws TicketUnauthorizedError on 401 and never leaks secrets in errors", async () => {
		await withMockOidcServer(
			{ grantTypes: ["authorization_code"], deviceEndpoint: false },
			async ({ baseUrl }) => {
				const secretToken = "very-secret-bearer-token";
				await assert.rejects(
					() => exchangeTicket(`${baseUrl}/ticket`, secretToken),
					(err) => {
						assert.ok(err instanceof TicketUnauthorizedError);
						assert.ok(!err.message.includes(secretToken));
						return true;
					},
				);
				await assert.rejects(
					() => exchangeTicket(`${baseUrl}/missing`, secretToken),
					(err) => {
						assert.ok(err instanceof TicketError);
						assert.equal(err.status, 404);
						assert.ok(!err.message.includes(secretToken));
						return true;
					},
				);
			},
		);
	});
});
