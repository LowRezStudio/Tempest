<script lang="ts" module>
	type InstanceTab = "content" | "presets";
	const instanceViewState = new Map<string, { tab: InstanceTab; contentScrollTop: number }>();
</script>

<script lang="ts">
	import { goto } from "$app/navigation";
	import { page } from "$app/state";
	import { CircleArrowUpIcon, DownloadIcon, PlusIcon } from "@hugeicons/core-free-icons";
	import { fade } from "svelte/transition";
	import InstanceHeader from "$lib/components/library/InstanceHeader.svelte";
	import InstancePresetsTab from "$lib/components/library/InstancePresetsTab.svelte";
	import InstanceModActions from "$lib/components/mods/InstanceModActions.svelte";
	import InstanceModList from "$lib/components/mods/InstanceModList.svelte";
	import ModStorageMenu from "$lib/components/mods/ModStorageMenu.svelte";
	import Icon from "$lib/components/ui/Icon.svelte";
	import { launchPresets } from "$lib/core/presets";
	import { browseFilter } from "$lib/mods/browse.svelte";
	import { isDraggingFiles } from "$lib/mods/drop.svelte";
	import { isPendingModRemoval, queueModRemoval } from "$lib/mods/pendingRemovals.svelte";
	import { openModUpdates } from "$lib/mods/updates.svelte";
	import { useInstallMods } from "$lib/mods/useInstallMods";
	import { m } from "$lib/paraglide/messages";
	import { createModsQuery } from "$lib/queries/mods";
	import { createRepoUpdatesQuery, prefetchRepoDiscover, updatableMods } from "$lib/queries/repo";
	import { instanceMap } from "$lib/stores/instance.svelte";
	import { processesList } from "$lib/stores/processes.svelte";
	import type { ModRecord } from "$lib/core/mods";

	type Tab = InstanceTab;
	const initialInstanceId = page.params.id!;
	const initialUrlTab = page.url.searchParams.get("tab");
	let activeTab = $state<Tab>(
		initialUrlTab === "presets"
			? "presets"
			: (instanceViewState.get(initialInstanceId)?.tab ?? "content"),
	);

	// Deep-link support: /instance/<id>?tab=presets overrides saved tab.
	$effect(() => {
		const tab = page.url.searchParams.get("tab");
		if (tab === "presets" || tab === "content") {
			activeTab = tab;
		}
	});

	// Persist active tab in memory so Back restores it without touching the URL or looping.
	$effect(() => {
		const id = page.params.id;
		if (!id) return;
		const prev = instanceViewState.get(id) ?? {
			tab: "content" as Tab,
			contentScrollTop: 0,
		};
		prev.tab = activeTab;
		instanceViewState.set(id, prev);
	});

	const instance = $derived(instanceMap.value[page.params.id!]);
	let isReady = $derived(instance?.state?.type === "prepared");

	$effect(() => {
		if (isReady) prefetchRepoDiscover(browseFilter.sort);
	});

	const { installMods: handleInstallMod } = useInstallMods(() => instance?.path);

	const modsQuery = createModsQuery(() => instance?.path ?? "");
	let modsList = $derived(
		(modsQuery.data ?? []).filter((mod) => !isPendingModRemoval(instance?.path ?? "", mod.Id)),
	);
	let isInitialLoading = $derived(modsQuery.isPending);
	// Only a manual refresh spins the button; background resyncs after edits stay silent.
	let isRefreshingMods = $state(false);
	let modSearch = $state("");
	let contentScrollEl = $state<HTMLDivElement | null>(null);
	let presetsTab = $state<InstancePresetsTab | null>(null);

	function saveScrollState(id: string) {
		const prev = instanceViewState.get(id) ?? {
			tab: activeTab,
			contentScrollTop: 0,
		};
		prev.tab = activeTab;
		if (contentScrollEl) prev.contentScrollTop = contentScrollEl.scrollTop;
		instanceViewState.set(id, prev);
	}

	let restoredContentFor = "";
	$effect(() => {
		const id = page.params.id;
		if (!id || activeTab !== "content" || !contentScrollEl || restoredContentFor === id) return;
		restoredContentFor = id;
		const target = instanceViewState.get(id)?.contentScrollTop ?? 0;
		if (target > 0) {
			requestAnimationFrame(() => {
				if (contentScrollEl) contentScrollEl.scrollTop = target;
			});
		}
	});

	const updatesQuery = createRepoUpdatesQuery(() => ({
		patch: instance?.version ?? "",
		mods: updatableMods(modsList),
	}));
	const updates = $derived(new Map((updatesQuery.data ?? []).map((u) => [u.id, u])));
	const updateCount = $derived([...updates.values()].filter((u) => u.updateAvailable).length);

	function openModPage(modId: string, tab: "readme" | "versions" = "readme") {
		if (!instance) return;
		saveScrollState(instance.id);
		const params = new URLSearchParams({ instance: instance.id });
		if (tab !== "readme") params.set("tab", tab);
		void goto(`/browse/${encodeURIComponent(modId)}?${params}`);
	}

	function handleRemoveMod(modName: string) {
		if (!instance) return;
		const mod = modsList.find((item) => item.Name === modName);
		if (mod) queueModRemoval(instance.path, mod);
	}

	async function handleRefreshMods() {
		isRefreshingMods = true;
		try {
			await modsQuery.refetch();
		} finally {
			isRefreshingMods = false;
		}
	}

	$effect(() => {
		if (!instance) {
			goto("/");
		}
	});

	let isRunning = $derived(processesList.value.some((p) => p.instance?.id === instance?.id));
	const takesDrops = $derived(activeTab === "content" && isReady);

	function handleOpenFiles(mod: ModRecord) {
		openModPage(mod.Id);
	}
</script>

{#snippet modActions()}
	{#if instance}
		{#if updateCount > 0}
			<button
				class="text-primary flex cursor-pointer items-center gap-1 text-xs whitespace-nowrap hover:underline"
				onclick={() => openModUpdates(instance.path)}
			>
				<Icon icon={CircleArrowUpIcon} size={12} />
				{m.home_updates({ count: updateCount })}
			</button>
		{/if}
		<ModStorageMenu {instance} {isRunning} />
		{#if modsList.length > 0}
			<InstanceModActions bind:query={modSearch} />
		{/if}
	{/if}
{/snippet}

{#snippet presetActions()}
	{#if launchPresets.value.length > 0}
		<button type="button" class="btn btn-primary btn-sm" onclick={() => presetsTab?.add()}>
			<Icon icon={PlusIcon} size={14} />
			{m.instance_preset_add()}
		</button>
	{/if}
{/snippet}

<!-- On the Mods tab the whole page takes dropped mod files -->
<div class="relative flex h-full flex-col" data-mod-drop={takesDrops ? "" : undefined}>
	{#if takesDrops && isDraggingFiles.value}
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
				{m.mods_drop_hint({ name: instance?.label ?? "" })}
			</p>
		</div>
	{/if}
	{#if instance}
		<InstanceHeader
			{instance}
			tabs={[
				{
					name: m.instance_content(),
					value: "content",
					count: modsQuery.data ? modsList.length : undefined,
				},
				{
					name: m.instance_presets(),
					value: "presets",
					count: launchPresets.value.length,
				},
			]}
			bind:activeTab
			actions={activeTab === "content" ? modActions : presetActions}
		/>
	{/if}

	<!-- Content Area -->
	<div class="flex min-h-0 flex-1 flex-col overflow-hidden">
		{#if activeTab === "content"}
			<div
				bind:this={contentScrollEl}
				class="min-h-0 flex-1 [scrollbar-gutter:stable] overflow-x-hidden overflow-y-auto"
			>
				<div class="px-4 pt-3 pb-6">
					{#if isInitialLoading}
						<div
							class="flex h-80 flex-col items-center justify-center gap-4 text-center"
						>
							<span class="loading loading-spinner loading-lg opacity-30"></span>
							<p class="text-base-content/70 text-lg font-semibold">
								{m.common_loading()}
							</p>
						</div>
					{:else if instance}
						<InstanceModList
							mods={modsList}
							gamePath={instance.path}
							bind:query={modSearch}
							{isReady}
							{isRunning}
							isLoading={isRefreshingMods}
							{updates}
							onRefresh={handleRefreshMods}
							onRemoveMod={handleRemoveMod}
							onOpenFiles={handleOpenFiles}
							onOpenRepo={openModPage}
							onAddMod={handleInstallMod}
							onDiscover={() => void goto("/browse")}
						/>
					{/if}
				</div>
			</div>
		{:else if activeTab === "presets"}
			{#if instance}
				<InstancePresetsTab bind:this={presetsTab} {instance} />
			{/if}
		{/if}
	</div>
</div>
