<script lang="ts">
	import { PlusIcon, RefreshCwIcon, TrashIcon } from "@hugeicons/core-free-icons";
	import Icon from "$lib/components/ui/Icon.svelte";
	import Modal from "$lib/components/ui/Modal.svelte";
	import { m } from "$lib/paraglide/messages";
	import { invoke } from "$lib/platform/api";
	import RiftServerAccounts from "$lib/settings/RiftServerAccounts.svelte";
	import {
		loginServers,
		refreshLoginServer,
		refreshingLoginServers,
		removeLoginServer,
		upsertLoginServer,
	} from "$lib/stores/login-servers.svelte";

	let address = $state("");
	let adding = $state(false);
	let error = $state("");
	let refreshErrors = $state<Record<string, string>>({});
	let addOpen = $state(false);

	const servers = $derived(loginServers.value);

	function resetAddForm() {
		address = "";
		error = "";
	}

	function closeAddDialog() {
		addOpen = false;
		resetAddForm();
	}

	async function addLoginServer() {
		if (adding) return;
		adding = true;
		error = "";
		try {
			const result = await invoke("login-server:discover", { url: address });
			if (!result.ok) {
				error = m.settings_login_servers_discover_failed({ error: result.message });
				return;
			}
			upsertLoginServer(result.loginServer);
			closeAddDialog();
		} catch (error_) {
			console.error("Login server discovery failed unexpectedly:", error_);
			error = m.settings_login_servers_unexpected_failure();
		} finally {
			adding = false;
		}
	}

	async function handleRefresh(id: string) {
		const { [id]: _, ...rest } = refreshErrors;
		refreshErrors = rest;
		const result = await refreshLoginServer(id);
		if (!result.ok) {
			refreshErrors = {
				...refreshErrors,
				[id]: m.settings_login_servers_refresh_failed({ error: result.message }),
			};
		}
	}

	function handleRemove(id: string) {
		const { [id]: _, ...rest } = refreshErrors;
		refreshErrors = rest;
		removeLoginServer(id);
	}
</script>

<div class="flex flex-col gap-3">
	<div class="flex flex-col gap-2">
		{#each servers as server (server.id)}
			{@const isRefreshing = refreshingLoginServers.has(server.id)}
			{@const refreshError = refreshErrors[server.id]}
			<div class="bg-base-100 rounded-field border-base-300 flex flex-col border px-3 py-2">
				<div class="flex items-center gap-3">
					{#if server.rift?.iconUrl}
						<img
							src={server.rift.iconUrl}
							alt=""
							class="size-8 shrink-0 rounded object-cover"
						/>
					{/if}
					<div class="min-w-0 flex-1">
						<p class="truncate text-sm font-medium">{server.name}</p>
						{#if server.rift?.description}
							<p class="text-base-content/70 truncate text-xs">
								{server.rift.description}
							</p>
						{/if}
						<p class="text-base-content/60 truncate font-mono text-xs">
							{server.baseUrl}
						</p>
					</div>
					<div class="flex shrink-0 items-center gap-1">
						<button
							type="button"
							class="btn btn-ghost btn-xs shrink-0"
							disabled={isRefreshing}
							aria-label={m.settings_login_servers_refresh_name({
								name: server.name,
							})}
							onclick={() => void handleRefresh(server.id)}
						>
							<Icon
								icon={RefreshCwIcon}
								size={12}
								class={isRefreshing ? "animate-spin" : ""}
							/>
							{m.settings_login_servers_refresh()}
						</button>
						{#if !server.builtin}
							<button
								type="button"
								class="btn btn-ghost btn-xs text-error shrink-0"
								aria-label={m.settings_login_servers_remove_name({
									name: server.name,
								})}
								onclick={() => handleRemove(server.id)}
							>
								<Icon icon={TrashIcon} size={12} />
								{m.settings_login_servers_remove()}
							</button>
						{/if}
					</div>
				</div>
				{#if refreshError}
					<p role="alert" class="text-error mt-1 text-xs break-words">{refreshError}</p>
				{/if}
				{#if server.rift?.authTypes.includes("ticket") && server.rift.ticketEndpoint}
					<RiftServerAccounts {server} />
				{/if}
			</div>
		{/each}
	</div>

	<div class="flex justify-start">
		<button type="button" class="btn btn-sm" onclick={() => (addOpen = true)}>
			<Icon icon={PlusIcon} size={14} />
			{m.settings_login_servers_add()}
		</button>
	</div>
</div>

<Modal
	bind:open={addOpen}
	title={m.settings_login_servers_add_title()}
	icon={PlusIcon}
	description={m.settings_login_servers_add_description()}
	class="max-w-lg"
	dismissible={!adding}
	closeOnOutsideClick={!adding}
	onsubmit={addLoginServer}
	onclose={resetAddForm}
>
	<div class="flex flex-col gap-3">
		<label class="flex flex-col gap-1">
			<span class="text-base-content/60 text-xs">{m.settings_login_servers_address()}</span>
			<input
				type="text"
				class="input input-sm w-full font-mono"
				placeholder={m.settings_login_servers_address_placeholder()}
				spellcheck="false"
				autocapitalize="off"
				required
				bind:value={address}
			/>
		</label>
		{#if error}
			<p role="alert" class="text-error text-xs break-words">{error}</p>
		{/if}
	</div>

	{#snippet actions()}
		<button
			type="button"
			class="btn btn-ghost btn-sm"
			disabled={adding}
			onclick={closeAddDialog}
		>
			{m.common_cancel()}
		</button>
		<button type="submit" class="btn btn-primary btn-sm" disabled={adding || !address.trim()}>
			{#if adding}
				<span class="loading loading-spinner loading-xs"></span>
			{:else}
				<Icon icon={PlusIcon} size={14} />
			{/if}
			{m.settings_login_servers_add()}
		</button>
	{/snippet}
</Modal>
