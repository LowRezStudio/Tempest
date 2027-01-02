<script lang="ts">
	import { goto } from "$app/navigation";
	import {
		CheckIcon,
		ChevronDownIcon,
		PreferenceHorizontalIcon,
		ServerIcon,
		UserRoundPlusIcon,
	} from "@hugeicons/core-free-icons";
	import { Popover } from "bits-ui";
	import Icon from "$lib/components/ui/Icon.svelte";
	import { m } from "$lib/paraglide/messages";
	import { createRiftSelectMutation } from "$lib/queries/rift";
	import { createActivePrivateServerAccount } from "$lib/stores/account.svelte";
	import { lastLaunchedInstance } from "$lib/stores/instance.svelte";
	import { openRiftLogin } from "$lib/stores/rift.svelte";

	const activeAccount = createActivePrivateServerAccount(
		() => lastLaunchedInstance.value?.launchOptions.loginServerId,
	);
	const selectAccount = createRiftSelectMutation();

	let open = $state(false);
	const server = $derived(activeAccount.server ?? activeAccount.riftServer);
	const displayName = $derived(activeAccount.displayName);
	const accounts = $derived(activeAccount.accounts);
</script>

{#if server}
	{#if displayName}
		<Popover.Root bind:open>
			<Popover.Trigger
				class="btn btn-ghost btn-sm titlebar-no-drag h-8 gap-1.5 px-2 font-medium"
				aria-label={displayName}
			>
				{#if server.rift?.iconUrl}
					<img
						src={server.rift.iconUrl}
						alt=""
						class="size-4 shrink-0 rounded object-cover"
					/>
				{:else}
					<Icon icon={ServerIcon} size={14} class="text-primary shrink-0" />
				{/if}
				<span class="status status-success status-xs"></span>
				<span class="max-w-28 truncate text-xs">{displayName}</span>
				<Icon icon={ChevronDownIcon} size={12} class="opacity-60" />
			</Popover.Trigger>

			<Popover.Portal>
				<Popover.Content
					data-popover-menu
					data-controller-scope={open ? "active" : undefined}
					sideOffset={6}
					align="end"
					class="bg-base-200 border-base-300 rounded-box popover-animate z-50 w-64 border p-2 shadow-xl"
				>
					<div class="flex items-center gap-2.5 px-2 py-1.5">
						{#if server.rift?.iconUrl}
							<img
								src={server.rift.iconUrl}
								alt=""
								class="size-7 shrink-0 rounded object-cover"
							/>
						{:else}
							<span
								class="bg-primary/15 text-primary flex size-7 shrink-0 items-center justify-center rounded"
							>
								<Icon icon={ServerIcon} size={14} />
							</span>
						{/if}
						<div class="min-w-0 flex-1">
							<p class="truncate text-sm font-semibold">{server.name}</p>
							<p class="text-base-content/60 truncate text-xs">
								{server.rift?.description || server.baseUrl}
							</p>
						</div>
					</div>

					{#if accounts.length > 0}
						<div class="border-base-300 mt-1.5 flex flex-col gap-0.5 border-t pt-1.5">
							{#each accounts as acc (acc.accountId)}
								{@const isSelected = activeAccount.selectedId === acc.accountId}
								<button
									type="button"
									class={[
										"rounded-field flex w-full cursor-pointer items-center gap-2 px-2 py-1.5 text-left text-xs transition-colors",
										isSelected
											? "bg-primary/12 text-primary font-medium"
											: "hover:bg-base-300",
									]}
									disabled={selectAccount.isPending}
									onclick={() => {
										if (!isSelected) {
											selectAccount.mutate({
												serverUrl: server.baseUrl,
												accountId: acc.accountId,
											});
										}
										open = false;
									}}
								>
									<span class="min-w-0 flex-1 truncate">{acc.displayName}</span>
									{#if isSelected}
										<Icon icon={CheckIcon} size={13} class="shrink-0" />
									{/if}
								</button>
							{/each}
						</div>
					{/if}

					<div class="border-base-300 mt-1.5 flex flex-col gap-0.5 border-t pt-1.5">
						<button
							type="button"
							class="btn btn-ghost btn-xs w-full justify-start gap-2"
							onclick={() => {
								open = false;
								openRiftLogin(server);
							}}
						>
							<Icon icon={UserRoundPlusIcon} size={13} />
							{m.rift_switch_account()}
						</button>
						<button
							type="button"
							class="btn btn-ghost btn-xs w-full justify-start gap-2"
							onclick={() => {
								open = false;
								void goto("/settings#login-servers");
							}}
						>
							<Icon icon={PreferenceHorizontalIcon} size={13} />
							{m.rift_manage_servers()}
						</button>
					</div>
				</Popover.Content>
			</Popover.Portal>
		</Popover.Root>
	{:else}
		<button
			type="button"
			class="btn btn-soft btn-primary btn-xs titlebar-no-drag gap-1.5"
			onclick={() => openRiftLogin(server)}
		>
			{#if server.rift?.iconUrl}
				<img
					src={server.rift.iconUrl}
					alt=""
					class="size-3.5 shrink-0 rounded-xs object-cover"
				/>
			{:else}
				<Icon icon={ServerIcon} size={12} />
			{/if}
			<span>{m.rift_sign_in()}</span>
		</button>
	{/if}
{/if}
