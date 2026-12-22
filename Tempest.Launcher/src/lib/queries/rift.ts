import { createMutation, createQuery, useQueryClient } from "@tanstack/svelte-query";
import { invoke } from "$lib/platform/api";
import type { RiftAccount, RiftAccountList, RiftLoginStartResult } from "$ipc/contract";

const accountsKey = (serverUrl: string) => ["rift", "accounts", serverUrl] as const;

/**
 * Signed-in Rift accounts for a login server, and which account is selected by default.
 * @param getServerUrl - Reactive getter returning the server base URL, or empty when disabled.
 * @returns The query.
 */
export const createRiftAccountsQuery = (getServerUrl: () => string) =>
	createQuery(() => {
		const serverUrl = getServerUrl();
		return {
			queryKey: accountsKey(serverUrl),
			queryFn: (): Promise<RiftAccountList> => invoke("rift-auth:accounts", { serverUrl }),
			enabled: !!serverUrl,
		};
	});

const createRiftAccountMutation = <V extends { serverUrl: string }, D>(
	run: (variables: V) => Promise<D>,
) => {
	const queryClient = useQueryClient();
	return createMutation(() => ({
		mutationFn: run,
		onSuccess: (_data, variables) =>
			void queryClient.invalidateQueries({ queryKey: accountsKey(variables.serverUrl) }),
	}));
};

export const startRiftLogin = (serverUrl: string): Promise<RiftLoginStartResult> =>
	invoke("rift-auth:start-login", { serverUrl });

export const completeRiftLogin = (sessionId: string): Promise<RiftAccount> =>
	invoke("rift-auth:complete-login", { sessionId });

export const cancelRiftLogin = (sessionId: string): Promise<void> =>
	invoke("rift-auth:cancel-login", { sessionId });

export const createRiftPasswordLoginMutation = () =>
	createRiftAccountMutation(
		(variables: { serverUrl: string; username: string; password: string }) =>
			invoke("rift-auth:password-login", variables),
	);

export const createRiftSelectMutation = () =>
	createRiftAccountMutation((variables: { serverUrl: string; accountId: string }) =>
		invoke("rift-auth:select", variables),
	);

export const createRiftRemoveMutation = () =>
	createRiftAccountMutation((variables: { serverUrl: string; accountId: string }) =>
		invoke("rift-auth:remove", variables),
	);
