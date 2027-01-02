<script lang="ts">
	import {
		CloudDownloadIcon,
		DownloadIcon,
		PlusIcon,
		RefreshCwIcon,
		ServerIcon,
	} from "@hugeicons/core-free-icons";
	import { useQueryClient } from "@tanstack/svelte-query";
	import { fade } from "svelte/transition";
	import HomeCommunity from "$lib/components/home/HomeCommunity.svelte";
	import HomeGreeting from "$lib/components/home/HomeGreeting.svelte";
	import HomeNews from "$lib/components/home/HomeNews.svelte";
	import HomeSingleInstance from "$lib/components/home/HomeSingleInstance.svelte";
	import InstanceCard from "$lib/components/library/InstanceCard.svelte";
	import NewInstanceOption from "$lib/components/library/NewInstanceOption.svelte";
	import Icon from "$lib/components/ui/Icon.svelte";
	import { autoImportInstances, autoImportState } from "$lib/core/auto-import.svelte";
	import { isDraggingFiles } from "$lib/mods/drop.svelte";
	import { m } from "$lib/paraglide/messages";
	import { createModsQueries } from "$lib/queries/mods";
	import { createActivePrivateServerAccount } from "$lib/stores/account.svelte";
	import { allInstances, lastLaunchedInstance } from "$lib/stores/instance.svelte";
	import { openRiftLogin } from "$lib/stores/rift.svelte";
	import { openInstanceWizard } from "$lib/stores/ui.svelte";
	import type { Instance } from "$lib/types/instance";

	const queryClient = useQueryClient();

	const playable = (instance: Instance) => instance.state.type === "prepared";

	const instances = $derived(allInstances.value);
	const featured = $derived.by(() => {
		const last = lastLaunchedInstance.value;
		if (last && playable(last)) return last;
		let best: Instance | undefined;
		for (const instance of instances.filter(playable)) {
			if (!best || (instance.lastPlayedAt ?? 0) > (best.lastPlayedAt ?? 0)) best = instance;
		}
		return best;
	});

	const activeAccount = createActivePrivateServerAccount(
		() => featured?.launchOptions.loginServerId,
	);
	const riftServer = $derived(activeAccount.riftServer);
	const has81Instance = $derived(instances.some((i) => i.version === "8.1"));
	const showRiftSpotlight = $derived(
		!!riftServer && (!activeAccount.displayName || !has81Instance),
	);

	const modLists = createModsQueries(() =>
		instances.length === 1
			? []
			: instances.filter((i) => i.state.type === "prepared").map((i) => i.path),
	);
	const singleInstance = $derived(instances.length === 1 ? instances[0] : undefined);
	const takesDrops = $derived(!!singleInstance && playable(singleInstance));
</script>

<div class="relative h-full" data-mod-drop={takesDrops ? "" : undefined}>
	{#if takesDrops && isDraggingFiles.value && singleInstance}
		<div
			class="rounded-box border-primary/60 bg-base-100/85 pointer-events-none absolute inset-3 z-40 flex flex-col items-center justify-center gap-2 border-2 border-dashed backdrop-blur-sm"
			transition:fade={{ duration: 120 }}
		>
			<div
				class="bg-primary/10 text-primary mb-1 flex size-14 items-center justify-center rounded-2xl"
			>
				<Icon icon={DownloadIcon} size={26} />
			</div>
			<p class="text-lg font-semibold">{m.mods_drop_title()}</p>
			<p class="text-base-content/60 text-sm">
				{m.mods_drop_hint({ name: singleInstance.label })}
			</p>
		</div>
	{/if}
	<div class="@container h-full scrollbar-gutter-stable overflow-y-auto">
		<div class="mx-auto flex min-h-full w-full max-w-7xl flex-col gap-5 px-6 py-5">
			<!-- Cozy greeting & clickable quips alongside quick instance controls -->
			<div class="flex flex-wrap items-end justify-between gap-4">
				<HomeGreeting instance={featured} {instances} />

				<div class="flex flex-wrap items-center gap-2">
					{#if autoImportState.scanning}
						<span class="badge badge-ghost badge-sm gap-1.5 py-2.5">
							<span class="loading loading-spinner loading-xs"></span>
							{m.auto_import_scanning()}
						</span>
					{/if}

					<button
						type="button"
						class="btn btn-primary btn-sm"
						onclick={() => openInstanceWizard()}
					>
						<Icon icon={PlusIcon} size={14} />
						{m.library_new_instance()}
					</button>
				</div>
			</div>

			<!-- Compact Rift spotlight when signed out or missing an 8.1 instance -->
			{#if showRiftSpotlight && riftServer}
				<section
					data-panel
					class="card card-border bg-base-200/90 border-primary/25 flex-row flex-wrap items-center justify-between gap-4 border px-4 py-3"
				>
					<div class="flex min-w-0 items-center gap-3">
						{#if riftServer.rift?.iconUrl}
							<img
								src={riftServer.rift.iconUrl}
								alt=""
								class="size-9 shrink-0 rounded-lg object-cover shadow-xs"
							/>
						{:else}
							<span
								class="bg-primary/15 text-primary flex size-9 shrink-0 items-center justify-center rounded-lg"
							>
								<Icon icon={ServerIcon} size={18} />
							</span>
						{/if}
						<div class="min-w-0">
							<h2 class="flex items-center gap-2 text-sm font-semibold">
								<span>{m.rift_spotlight_title()}</span>
								<span class="badge badge-primary badge-soft badge-xs">
									{m.rift_default_server_badge()}
								</span>
							</h2>
							<p class="text-base-content/65 text-xs">
								{m.rift_spotlight_description()}
							</p>
						</div>
					</div>
					<div class="flex shrink-0 flex-wrap items-center gap-2">
						{#if !activeAccount.displayName}
							<button
								type="button"
								class="btn btn-primary btn-sm"
								onclick={() => openRiftLogin(riftServer)}
							>
								{m.rift_sign_in()}
							</button>
						{/if}
						{#if !has81Instance}
							<button
								type="button"
								class="btn btn-sm"
								onclick={() => openInstanceWizard("download", "8.1")}
							>
								<Icon icon={CloudDownloadIcon} size={14} />
								{m.rift_download_81()}
							</button>
						{/if}
					</div>
				</section>
			{/if}

			<!-- All instances immediately alongside News & Social Media -->
			<div class="grid items-start gap-6 @5xl:grid-cols-[minmax(0,1fr)_20rem]">
				<section class="min-w-0">
					{#if instances.length === 0}
						{#if autoImportState.scanning}
							<div class="grid grid-cols-1 gap-4 @2xl:grid-cols-2">
								{#each [0, 1, 2] as idx (idx)}
									<div
										data-panel
										class="rounded-box border-base-300 bg-base-200 loading-shimmer flex min-h-44 flex-col justify-end gap-2 border p-4"
										aria-hidden="true"
									>
										<div class="bg-base-content/10 h-5 w-1/2 rounded"></div>
										<div class="bg-base-content/10 h-3 w-2/3 rounded"></div>
									</div>
								{/each}
							</div>
						{:else}
							<div
								data-panel
								class="card card-border bg-base-200 border-base-300 mx-auto max-w-2xl p-6"
							>
								<div class="flex flex-col gap-4">
									<div>
										<h2 class="mb-1 text-lg font-semibold">
											{m.library_empty_title()}
										</h2>
										<p class="text-base-content/60 text-sm">
											{m.library_about_instances()}
										</p>
									</div>
									<div class="grid gap-2 @lg:grid-cols-2">
										<NewInstanceOption tab="download" />
										<NewInstanceOption tab="folder" />
									</div>
									<div class="flex justify-end">
										<button
											type="button"
											class="btn btn-ghost btn-xs gap-1.5"
											onclick={() =>
												void autoImportInstances(queryClient, {
													includeDismissed: true,
												})}
										>
											<Icon icon={RefreshCwIcon} size={12} />
											{m.settings_scan_now()}
										</button>
									</div>
								</div>
							</div>
						{/if}
					{:else if instances.length === 1}
						<HomeSingleInstance instance={instances[0]} />
					{:else}
						<div class="grid grid-cols-1 gap-4 @2xl:grid-cols-2">
							{#each instances as instance (instance.id)}
								<InstanceCard {instance} mods={modLists.byPath[instance.path]} />
							{/each}
						</div>
					{/if}
				</section>

				<aside
					class="flex flex-col gap-4 @max-5xl:grid @max-5xl:grid-cols-2 @max-2xl:grid-cols-1 @5xl:sticky @5xl:top-5"
				>
					<HomeNews />
					<HomeCommunity />
				</aside>
			</div>
		</div>
	</div>
</div>
