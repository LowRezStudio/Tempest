<script lang="ts">
	import { TrashIcon, UserRoundPlusIcon } from "@hugeicons/core-free-icons";
	import Icon from "$lib/components/ui/Icon.svelte";
	import { m } from "$lib/paraglide/messages";
	import {
		createRiftAccountsQuery,
		createRiftRemoveMutation,
		createRiftSelectMutation,
	} from "$lib/queries/rift";
	import { openRiftLogin } from "$lib/stores/rift.svelte";
	import type { LoginServer } from "$lib/types/login-server";

	interface Props {
		server: LoginServer;
	}

	let { server }: Props = $props();

	const accountsQuery = createRiftAccountsQuery(() => server.baseUrl);
	const select = createRiftSelectMutation();
	const remove = createRiftRemoveMutation();

	const list = $derived(accountsQuery.data);
	const accounts = $derived(list?.accounts ?? []);
	const preferredFlow = $derived(server.rift?.oidc?.preferredFlow ?? null);
	const busy = $derived(
		select.isPending
			? select.variables.accountId
			: remove.isPending
				? remove.variables.accountId
				: null,
	);
	const error = $derived((accountsQuery.error ?? select.error ?? remove.error)?.message ?? "");

	const flowLabel = (flow: NonNullable<typeof preferredFlow>) => {
		if (flow === "device_code") return m.settings_login_servers_flow_device_code();
		if (flow === "authorization_code") {
			return m.settings_login_servers_flow_authorization_code();
		}
		return m.settings_login_servers_flow_password();
	};
</script>

<div class="border-base-300 mt-2 flex flex-col gap-2 border-t pt-2">
	{#if preferredFlow}
		<div class="flex flex-wrap items-center justify-between gap-2">
			<span class="badge badge-ghost badge-xs">{flowLabel(preferredFlow)}</span>
			<button type="button" class="btn btn-xs" onclick={() => openRiftLogin(server)}>
				<Icon icon={UserRoundPlusIcon} size={12} />
				{accounts.length > 0
					? m.settings_login_servers_add_account()
					: m.settings_login_servers_sign_in()}
			</button>
		</div>
		{#if accounts.length > 0}
			<div class="flex flex-col gap-1">
				{#each accounts as account (account.accountId)}
					{@const selected = list?.selectedId === account.accountId}
					<div class="flex items-center gap-2 text-xs">
						<input
							id={`rift-account-${server.id}-${account.accountId}`}
							type="radio"
							class="radio radio-xs shrink-0"
							name={`rift-account-${server.id}`}
							checked={selected}
							disabled={!!busy}
							aria-label={m.settings_login_servers_use_account({
								name: account.displayName,
							})}
							onchange={() =>
								select.mutate({
									serverUrl: server.baseUrl,
									accountId: account.accountId,
								})}
						/>
						<label
							for={`rift-account-${server.id}-${account.accountId}`}
							class="min-w-0 flex-1 cursor-pointer truncate"
						>
							{account.displayName}
						</label>
						<button
							type="button"
							class="btn btn-ghost btn-xs text-error shrink-0"
							disabled={!!busy}
							onclick={() =>
								remove.mutate({
									serverUrl: server.baseUrl,
									accountId: account.accountId,
								})}
						>
							{#if busy === account.accountId}
								<span class="loading loading-spinner loading-xs"></span>
							{:else}
								<Icon icon={TrashIcon} size={12} />
							{/if}
							{m.settings_login_servers_remove()}
						</button>
					</div>
				{/each}
			</div>
		{:else if list}
			<p class="text-base-content/60 text-xs">{m.settings_login_servers_no_accounts()}</p>
		{/if}
	{:else}
		<p class="text-warning text-xs">{m.settings_login_servers_ticket_unsupported()}</p>
	{/if}
	{#if error}
		<p class="text-error text-xs break-words">{error}</p>
	{/if}
</div>
