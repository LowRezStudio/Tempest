<script lang="ts">
	import {
		CodeXmlIcon,
		CpuIcon,
		FileBoxIcon,
		FileDownIcon,
		InfoIcon,
		LayersIcon,
		PackageOpenIcon,
		RefreshCwIcon,
		SaveIcon,
		SearchIcon,
		SearchXIcon,
	} from "@hugeicons/core-free-icons";
	import { Tooltip } from "bits-ui";
	import { SvelteSet } from "svelte/reactivity";
	import { slide } from "svelte/transition";
	import Icon from "$lib/components/ui/Icon.svelte";
	import Modal from "$lib/components/ui/Modal.svelte";
	import { openModFolder, type ModRecord } from "$lib/core/mods";
	import { browseFilter } from "$lib/mods/browse.svelte";
	import {
		missingDependencies,
		offerMissingDependencies,
		turnedOff,
	} from "$lib/mods/dependencies";
	import { ModChangeCancelledError } from "$lib/mods/enable";
	import { justInstalled, pendingInstalls } from "$lib/mods/pendingInstalls.svelte";
	import { deprecationOf, switchToReplacement } from "$lib/mods/replacement";
	import { m } from "$lib/paraglide/messages";
	import { invoke } from "$lib/platform/api";
	import { getQueryClient } from "$lib/queries/client";
	import {
		createDisableModMutation,
		createEnableModMutation,
		createInstalledIconsQuery,
		createMigrateModsMutation,
		createModConfigsQuery,
		createReorderModsMutation,
	} from "$lib/queries/mods";
	import {
		createRepoModsQuery,
		createRepoVersionCountsQuery,
		prefetchRepoDiscover,
	} from "$lib/queries/repo";
	import { sharesGameFolder } from "$lib/stores/instance.svelte";
	import { addToast } from "$lib/stores/ui.svelte";
	import { createReorderable } from "$lib/utils/reorder.svelte";
	import InstalledModRow from "./InstalledModRow.svelte";
	import InstallQueuePanel from "./InstallQueuePanel.svelte";
	import type { PendingInstall } from "$lib/mods/pendingInstalls.svelte";
	import type { RepoUpdate } from "$lib/queries/repo";

	interface Props {
		mods: ModRecord[];
		gamePath: string;
		/** Search over name, author and id, typed into the tabs' row */
		query: string;
		/** The instance is set up and can take mods. */
		isReady: boolean;
		isRunning: boolean;
		isLoading: boolean;
		/** Repository update checks keyed by mod id */
		updates: Map<string, RepoUpdate>;
		onRefresh: () => void;
		onRemoveMod: (name: string) => void;
		onOpenFiles: (mod: ModRecord) => void;
		onOpenRepo: (modId: string, tab?: "readme" | "versions") => void;
		onAddMod: () => void;
		onDiscover: () => void;
	}

	let {
		mods,
		gamePath,
		query = $bindable(),
		isReady,
		isRunning,
		isLoading,
		updates,
		onRefresh,
		onRemoveMod,
		onOpenFiles,
		onOpenRepo,
		onAddMod,
		onDiscover,
	}: Props = $props();

	// Looked up per installed V2 mod (plain GETs; unknown ids come back empty), so the repo
	// features don't depend on the update check, which only adds the update info.
	const v2ModIds = () => mods.filter((mod) => mod.Kind === "V2").map((mod) => mod.Id);
	const v2StorePaths = () =>
		Object.fromEntries(
			mods
				.filter((mod) => mod.Kind === "V2" && mod.StorePath)
				.map((m) => [m.Id, m.StorePath]),
		);
	const modIds = () => mods.map((mod) => mod.Id);
	const repoMods = createRepoModsQuery(v2ModIds);
	// The package's own icon stands in when the repository has none (local or unpublished mods).
	const installedIcons = createInstalledIconsQuery(() => gamePath, v2ModIds, v2StorePaths);
	const modConfigs = createModConfigsQuery(() => gamePath, modIds);
	const versionCounts = createRepoVersionCountsQuery(() => [...(repoMods.data?.keys() ?? [])]);
	const unmigratedV2Count = $derived(
		mods.filter((mod) => mod.Kind === "V2" && mod.Loader !== "V3").length,
	);
	const v3Count = $derived(mods.filter((mod) => mod.Loader === "V3").length);
	const isV3Mode = $derived(
		mods.length > 0 && unmigratedV2Count === 0 && mods.some((mod) => mod.Loader === "V3"),
	);
	const migrateMutation = createMigrateModsMutation();
	const reorderMutation = createReorderModsMutation();
	const reordering = $derived(reorderMutation.isPending);
	let tbodyEl: HTMLTableSectionElement | undefined = $state();

	const pending = $derived(pendingInstalls.value.filter((p) => p.gamePath === gamePath));
	const inRow = (p: PendingInstall) => p.inPlace && mods.some((mod) => mod.Id === p.modId);
	const editing = $derived(new Map(pending.filter(inRow).map((p) => [p.modId, p] as const)));
	const active = $derived(pending.filter((p) => !inRow(p)));
	const isMigrating = $derived(active.some((p) => p.operation === "migrate"));

	const canReorder = $derived(
		isV3Mode && !query.trim() && !isMigrating && !reordering && !isRunning,
	);

	async function commitReorder(nextMods: ModRecord[]) {
		try {
			await reorderMutation.mutateAsync({ gamePath, nextMods });
		} catch (error) {
			addToast({ message: errorMessage(error), tone: "error" });
		}
	}

	const reorder = createReorderable<ModRecord>({
		ids: () => shown.map((mod) => mod.Id),
		container: () => tbodyEl,
		onReorder: (ids) => {
			const byId = new Map(mods.map((mod) => [mod.Id, mod]));
			const nextMods = ids.map((id) => byId.get(id)).filter((m): m is ModRecord => !!m);
			if (nextMods.length === mods.length) void commitReorder(nextMods);
		},
	});

	async function runMigration(to: "v2" | "v3") {
		const count = to === "v3" ? unmigratedV2Count : v3Count;
		if (isMigrating || isRunning || count === 0) return;
		try {
			await migrateMutation.mutateAsync({ gamePath, count, to });
		} catch (error) {
			// Stays until dismissed: it can list the mods to remove first.
			addToast({ message: errorMessage(error), tone: "error", duration: 0 });
		}
	}
	let configOpen = $state(false);
	let configTitle = $state("");
	let selectedConfig = $state("");
	let originalConfig = $state("");
	let configModId = $state("");
	let savingConfig = $state(false);

	const priorityById = $derived(new Map(mods.map((mod, i) => [mod.Id, i + 1])));

	const shown = $derived.by(() => {
		const q = query.trim().toLowerCase();
		if (!q) return mods;
		return mods.filter((mod) =>
			[mod.Name, mod.Author, mod.Id].some((s) => s?.toLowerCase().includes(q)),
		);
	});

	// Dependencies no enabled mod of the list satisfies, per mod; the row offers to fetch them.
	const missingByMod = $derived(
		new Map(
			mods.flatMap((mod) => {
				const missing = missingDependencies(mod, mods);
				return missing.length > 0 ? [[mod.Id, missing] as const] : [];
			}),
		),
	);
	// Everything it misses is only turned off, so the row asks to turn it on, not to install.
	const onlyTurnedOff = (mod: ModRecord) =>
		missingByMod.get(mod.Id)?.every((dep) => turnedOff(mods, dep.id, [dep.requirement])) ??
		false;

	const enableMutation = createEnableModMutation();
	const disableMutation = createDisableModMutation();
	const togglingModIds = new SvelteSet<string>();

	const errorMessage = (error: unknown) =>
		error instanceof Error ? error.message : String(error);

	function portal(node: HTMLElement) {
		document.body.append(node);
		return {
			destroy() {
				node.remove();
			},
		};
	}

	// Ignore a second click until the CLI and the list refresh both finish.
	async function toggle(mod: ModRecord) {
		if (togglingModIds.has(mod.Id)) return;
		togglingModIds.add(mod.Id);
		try {
			await (mod.Enabled ? disableMutation : enableMutation).mutateAsync({
				gamePath,
				modName: mod.Name,
			});
		} catch (error) {
			if (error instanceof ModChangeCancelledError) return;
			addToast({ message: `${mod.Name}: ${errorMessage(error)}`, tone: "error" });
		} finally {
			togglingModIds.delete(mod.Id);
		}
	}

	function fetchMissing(mod: ModRecord) {
		const missing = missingByMod.get(mod.Id);
		if (missing) void offerMissingDependencies(gamePath, mod.Name, missing);
	}

	async function replaceDeprecated(mod: ModRecord, replacement: string) {
		if (togglingModIds.has(mod.Id)) return;
		togglingModIds.add(mod.Id);
		try {
			await switchToReplacement(gamePath, mod, replacement);
		} finally {
			togglingModIds.delete(mod.Id);
		}
	}

	function viewConfig(mod: ModRecord, config: string) {
		configTitle = mod.Name;
		selectedConfig = config;
		originalConfig = config;
		configModId = mod.Id;
		configOpen = true;
	}

	async function saveConfig() {
		if (savingConfig || selectedConfig === originalConfig) return;
		savingConfig = true;
		try {
			await invoke("mods:write-config", {
				gamePath,
				modId: configModId,
				text: selectedConfig,
			});
			originalConfig = selectedConfig;
			void getQueryClient()?.invalidateQueries({ queryKey: ["mods", gamePath, "configs"] });
			addToast({ message: "Mod config saved", tone: "success" });
		} catch (error) {
			addToast({
				message: error instanceof Error ? error.message : String(error),
				tone: "error",
			});
		} finally {
			savingConfig = false;
		}
	}

	function open(mod: ModRecord) {
		if (repoMods.data?.has(mod.Id)) onOpenRepo(mod.Id);
		else onOpenFiles(mod);
	}

	async function handleOpenFolder(mod: ModRecord) {
		try {
			await openModFolder(gamePath, mod);
		} catch (error) {
			addToast({ message: `${mod.Name}: ${errorMessage(error)}`, tone: "error" });
		}
	}

	const empty = $derived(mods.length === 0 && active.length === 0);
	// One tile per kind of mod, fanned out above the empty state
	const emptyTiles = [
		{ icon: FileBoxIcon, at: "left-0 top-2 -rotate-12" },
		{ icon: CpuIcon, at: "right-0 top-2 rotate-12" },
		{ icon: CodeXmlIcon, at: "left-1/2 top-0 -translate-x-1/2" },
	];
</script>

<div class="@container">
	<InstallQueuePanel {gamePath} {isRunning} {active} />
	{#if empty}
		<div class="flex flex-col items-center px-6 py-14 text-center">
			<div class="relative mb-6 h-16 w-36" aria-hidden="true">
				{#each emptyTiles as tile, i (i)}
					<div
						class="bg-base-200 border-base-content/10 text-base-content/50 absolute flex size-14 items-center justify-center rounded-2xl border shadow-lg shadow-black/20 {tile.at}"
					>
						<Icon icon={tile.icon} size={24} />
					</div>
				{/each}
			</div>
			<h2 class="text-xl font-bold">{m.mods_empty_title()}</h2>
			<p class="text-base-content/60 mt-1 max-w-md text-sm">{m.mods_empty_hint()}</p>
			<div class="mt-5 flex gap-2">
				<button
					class="btn btn-primary btn-sm"
					disabled={!isReady}
					onpointerenter={() => prefetchRepoDiscover(browseFilter.sort)}
					onfocus={() => prefetchRepoDiscover(browseFilter.sort)}
					onclick={onDiscover}
				>
					<Icon icon={SearchIcon} size={14} />
					{m.instance_find_mods()}
				</button>
				<button class="btn btn-sm" onclick={onAddMod}>
					<Icon icon={PackageOpenIcon} size={14} />
					{m.instancemenu_install_mod()}
				</button>
			</div>
		</div>
	{:else if mods.length > 0}
		{#if unmigratedV2Count > 0 && !isMigrating}
			<div
				data-panel
				class="bg-base-200 border-base-300 rounded-box mb-3 flex items-center gap-3 border px-4 py-2.5"
				transition:slide={{ duration: 150 }}
			>
				<div
					class="bg-base-300 text-base-content/70 flex size-10 shrink-0 items-center justify-center rounded-lg"
				>
					<Icon icon={LayersIcon} size={18} />
				</div>
				<div class="min-w-0 flex-1">
					<p class="truncate text-sm font-bold">
						{unmigratedV2Count === 1
							? m.mods_migrate_banner_title_one()
							: m.mods_migrate_banner_title({ count: unmigratedV2Count })}
					</p>
					<p class="truncate text-xs opacity-70">
						{m.mods_migrate_banner_hint()}
					</p>
				</div>
				<button
					class="btn btn-primary btn-sm shrink-0"
					disabled={isRunning}
					onclick={() => runMigration("v3")}
				>
					{m.mods_migrate_action()}
				</button>
			</div>
		{/if}
		<!-- Fixed layout: the name column takes what is left and truncates instead of pushing the others -->
		<div data-panel class="bg-base-200 border-base-300 rounded-box overflow-hidden border">
			<table class="table table-fixed">
				<colgroup>
					{#if isV3Mode}
						<col class="w-10" />
					{/if}
					<col />
					<col class="w-[30%]" />
					<col class="w-16" />
					<col class="w-60" />
				</colgroup>
				<thead>
					<tr>
						{#if isV3Mode}
							<th class="pr-0 pl-3 text-center" title={m.mods_priority_hint()}>
								{#if reordering}
									<span class="loading loading-spinner loading-xs"></span>
								{:else}
									{m.mods_priority_header()}
								{/if}
							</th>
						{/if}
						<th class={isV3Mode ? "pl-2" : undefined}>{m.common_name()}</th>
						<th>{m.common_version()}</th>
						<th class="text-center">{m.common_enabled()}</th>
						<th class="text-right">
							<div class="inline-flex items-center justify-end gap-2">
								{#if isV3Mode || isReady}
									<Tooltip.Root delayDuration={150}>
										<Tooltip.Trigger
											class="hover:text-primary inline-flex cursor-pointer items-center justify-center opacity-60 transition-opacity hover:opacity-100"
											aria-label={m.mods_priority_hint()}
										>
											<Icon icon={InfoIcon} size={14} />
										</Tooltip.Trigger>
										<Tooltip.Portal>
											<Tooltip.Content
												class="bg-base-300 text-base-content border-base-content/12 popover-animate rounded-box z-50 w-72 space-y-2 border p-3 text-left text-xs font-normal shadow-xl"
												align="end"
												side="top"
												sideOffset={6}
											>
												{#if isV3Mode}
													<p class="leading-relaxed">
														{m.mods_priority_hint()}
													</p>
													<p class="text-base-content/70 leading-relaxed">
														{m.mods_downgrade_hint()}
														{#if !sharesGameFolder(gamePath)}
															<button
																type="button"
																class="link font-medium disabled:no-underline disabled:opacity-60"
																title={m.mods_downgrade_tooltip()}
																disabled={isMigrating || isRunning}
																onclick={() => runMigration("v2")}
															>
																{m.mods_downgrade_action()}
															</button>
														{/if}
													</p>
												{/if}
												{#if isReady}
													<p
														class="text-base-content/70 flex items-start gap-1.5 leading-relaxed"
													>
														<Icon
															icon={FileDownIcon}
															size={13}
															class="mt-0.5 shrink-0 opacity-80"
														/>
														<span>{m.mods_drop_anywhere()}</span>
													</p>
												{/if}
											</Tooltip.Content>
										</Tooltip.Portal>
									</Tooltip.Root>
								{/if}
								<button
									class="hover:text-primary inline-flex max-w-full cursor-pointer items-center gap-1 text-sm font-semibold tabular-nums transition-colors disabled:opacity-40"
									onclick={onRefresh}
									disabled={isLoading}
									aria-busy={isLoading}
								>
									<span
										class="flex size-3.5 shrink-0 items-center justify-center"
										aria-hidden="true"
									>
										{#if isLoading}
											<span class="loading loading-spinner size-3.5"></span>
										{:else}
											<Icon icon={RefreshCwIcon} size={14} />
										{/if}
									</span>
									{m.common_refresh()}
								</button>
							</div>
						</th>
					</tr>
				</thead>
				<tbody bind:this={tbodyEl} class:dragging={!!reorder.drag}>
					{#each shown as mod, index (mod.Id)}
						{@const repo = repoMods.data?.get(mod.Id)}
						<!-- Waits for the repository so a listed mod's icon never swaps in after the package's. -->
						<InstalledModRow
							{mod}
							config={modConfigs.data?.get(mod.Id)}
							{repo}
							icon={mod.Kind === "V2" &&
							(repoMods.pendingIds.has(mod.Id) || installedIcons.isPending)
								? undefined
								: (repo?.icon ?? installedIcons.data?.get(mod.Id) ?? null)}
							update={updates.get(mod.Id)}
							busy={editing.get(mod.Id)}
							locked={isMigrating || active.some((p) => p.modId === mod.Id)}
							missing={missingByMod.get(mod.Id)}
							missingTurnedOff={onlyTurnedOff(mod)}
							versionCount={versionCounts.data?.get(mod.Id) ?? 0}
							{isRunning}
							fresh={justInstalled.has(mod.Id)}
							onToggle={toggle}
							onOpen={open}
							onOpenVersions={(mod) => onOpenRepo(mod.Id, "versions")}
							onViewConfig={viewConfig}
							onOpenFolder={handleOpenFolder}
							onRemove={(mod) => onRemoveMod(mod.Name)}
							onFetchMissing={fetchMissing}
							deprecation={deprecationOf(mod, repo)}
							replacing={togglingModIds.has(mod.Id)}
							onReplace={replaceDeprecated}
							showPriority={isV3Mode}
							priority={priorityById.get(mod.Id) ?? index + 1}
							slotStyle={canReorder ? reorder.shiftFor(index) : ""}
							isGhost={reorder.drag?.id === mod.Id}
							onpointerdown={canReorder
								? reorder.pointerdown(mod.Id, index, mod)
								: undefined}
						/>
					{/each}
					{#if shown.length === 0}
						<tr>
							<td colspan={isV3Mode ? 5 : 4}>
								<div
									class="text-base-content/60 flex flex-col items-center gap-2 py-10 text-center"
								>
									<Icon icon={SearchXIcon} size={32} class="opacity-60" />
									<p class="text-sm">{m.mods_no_match()}</p>
									<button class="link text-sm" onclick={() => (query = "")}>
										{m.repo_clear_filters()}
									</button>
								</div>
							</td>
						</tr>
					{/if}
				</tbody>
			</table>
		</div>
	{/if}
</div>

<Modal bind:open={configOpen} title={configTitle} class="max-w-3xl" onsubmit={saveConfig}>
	<textarea
		class="textarea textarea-bordered bg-base-200 h-[65vh] w-full resize-y font-mono text-sm leading-relaxed"
		bind:value={selectedConfig}
		spellcheck="false"
		aria-label={configTitle}></textarea>
	{#snippet actions()}
		<button
			class="btn btn-primary btn-sm"
			type="submit"
			disabled={savingConfig || selectedConfig === originalConfig}
		>
			{#if savingConfig}
				<span class="loading loading-spinner loading-xs"></span>
			{:else}
				<Icon icon={SaveIcon} size={14} />
			{/if}
			Save
		</button>
	{/snippet}
</Modal>

{#if reorder.drag && canReorder}
	{@const draggedMod = reorder.drag.item}
	{@const draggedRepo = repoMods.data?.get(draggedMod.Id)}
	<div
		use:portal
		class="drag-clone pointer-events-none fixed z-[100]"
		style:top={`${reorder.pointerY - reorder.drag.offsetY}px`}
		style:left={`${reorder.pointerX - reorder.drag.offsetX}px`}
		style:width={`${reorder.drag.width}px`}
		aria-hidden="true"
		inert
	>
		<table
			class="bg-base-200 border-base-300 rounded-box table table-fixed overflow-hidden border"
		>
			<colgroup>
				<col class="w-10" />
				<col />
				<col class="w-[30%]" />
				<col class="w-16" />
				<col class="w-60" />
			</colgroup>
			<tbody>
				<InstalledModRow
					mod={draggedMod}
					config={modConfigs.data?.get(draggedMod.Id)}
					repo={draggedRepo}
					icon={draggedRepo?.icon ?? installedIcons.data?.get(draggedMod.Id) ?? null}
					update={updates.get(draggedMod.Id)}
					locked={true}
					missing={missingByMod.get(draggedMod.Id)}
					missingTurnedOff={onlyTurnedOff(draggedMod)}
					versionCount={versionCounts.data?.get(draggedMod.Id) ?? 0}
					{isRunning}
					fresh={false}
					onToggle={() => {}}
					onOpen={() => {}}
					onOpenVersions={() => {}}
					onViewConfig={() => {}}
					onOpenFolder={() => {}}
					onRemove={() => {}}
					onFetchMissing={() => {}}
					deprecation={deprecationOf(draggedMod, draggedRepo)}
					replacing={false}
					onReplace={() => {}}
					showPriority={true}
					priority={reorder.toIndex + 1}
				/>
			</tbody>
		</table>
	</div>
{/if}

<style>
	:global(.mod-slot) {
		touch-action: none;
		position: relative;
		z-index: 1;
	}
	/* Transitions only while dragging so the drop reorder is instant (no glitch). */
	.dragging :global(.mod-slot) {
		will-change: transform;
		transition: transform 200ms ease;
	}
	:global(.mod-slot.is-ghost) {
		z-index: 0;
		opacity: 0.3;
		border-radius: 0.5rem;
	}
	.drag-clone {
		filter: drop-shadow(0 8px 16px rgba(0, 0, 0, 0.45));
		transform: scale(1.02);
		transform-origin: center center;
		opacity: 0.95;
	}
</style>
