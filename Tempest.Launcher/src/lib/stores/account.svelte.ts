// Reactive helper for the user's active private server (Rift-first) account.
// Used by the top bar account menu, home greeting, and Settings > General.
import { createRiftAccountsQuery } from "$lib/queries/rift";
import { DEFAULT_RIFT_SERVER_ID, loginServers } from "$lib/stores/login-servers.svelte";
import type { RiftAccount } from "$ipc/contract";
import type { LoginServer } from "$lib/types/login-server";

export function findRiftServer(): LoginServer | undefined {
	return loginServers.value.find((s) => s.id === DEFAULT_RIFT_SERVER_ID) ?? loginServers.value[0];
}

function supportsRiftAccounts(server: LoginServer | undefined): server is LoginServer {
	return !!server?.rift?.authTypes.includes("ticket") && !!server.rift.ticketEndpoint;
}

/**
 * Resolves the signed-in account for the preferred private server (falling back to the
 * built-in Rift server) so greetings and chrome call the user by their account name.
 * @param getPreferredServerId Optional reactive getter for the active instance's login server id.
 * @returns Reactive private server and account state.
 */
export function createActivePrivateServerAccount(getPreferredServerId?: () => string | undefined) {
	const riftServer = $derived(findRiftServer());
	const preferredServer = $derived.by(() => {
		const id = getPreferredServerId?.();
		if (!id) return undefined;
		const match = loginServers.value.find((s) => s.id === id);
		return supportsRiftAccounts(match) ? match : undefined;
	});

	const preferredQuery = createRiftAccountsQuery(() => preferredServer?.baseUrl ?? "");
	const riftQuery = createRiftAccountsQuery(() =>
		supportsRiftAccounts(riftServer) ? riftServer.baseUrl : "",
	);

	const active = $derived.by(() => {
		const pickAccount = (
			list: { accounts: RiftAccount[]; selectedId: string | null } | undefined,
		) => {
			if (!list || list.accounts.length === 0) return null;
			return (
				list.accounts.find((a) => a.accountId === list.selectedId) ??
				list.accounts[0] ??
				null
			);
		};

		if (preferredServer) {
			const acc = pickAccount(preferredQuery.data);
			if (acc) {
				return {
					server: preferredServer,
					account: acc,
					accounts: preferredQuery.data?.accounts ?? [],
					selectedId: preferredQuery.data?.selectedId ?? null,
				};
			}
		}

		const riftAcc = pickAccount(riftQuery.data);
		return {
			server: riftServer,
			account: riftAcc,
			accounts: riftQuery.data?.accounts ?? [],
			selectedId: riftQuery.data?.selectedId ?? null,
		};
	});

	return {
		get riftServer() {
			return riftServer;
		},
		get server() {
			return active.server;
		},
		get account() {
			return active.account;
		},
		get accounts() {
			return active.accounts;
		},
		get selectedId() {
			return active.selectedId;
		},
		get displayName() {
			const trimmed = active.account?.displayName.trim() ?? "";
			return trimmed.length > 0 ? trimmed : null;
		},
		get isLoading() {
			return riftQuery.isPending || (!!preferredServer && preferredQuery.isPending);
		},
	};
}
