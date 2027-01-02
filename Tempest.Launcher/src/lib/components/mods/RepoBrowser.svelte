<script lang="ts">
	import {
		Cancel01Icon,
		CodeXmlIcon,
		CpuIcon,
		FileBoxIcon,
		LayersIcon,
		RefreshCwIcon,
		SearchIcon,
		SearchXIcon,
		SlidersHorizontalIcon,
		SmileIcon,
		StarIcon,
	} from "@hugeicons/core-free-icons";
	import { createVirtualizer } from "@tanstack/svelte-virtual";
	import { untrack } from "svelte";
	import Icon, { type IconData } from "$lib/components/ui/Icon.svelte";
	import { openModFolder, type ModRecord } from "$lib/core/mods";
	import {
		browseFilter as f,
		clearBrowseFilters,
		compatibleWith,
		isHiddenTag,
		isMemeMod,
		kinds,
		matches,
	} from "$lib/mods/browse.svelte";
	import { installQueue } from "$lib/mods/installQueue.svelte";
	import { kindHint, kindLabel } from "$lib/mods/listing";
	import { pendingInstalls } from "$lib/mods/pendingInstalls.svelte";
	import {
		flushPendingModRemovals,
		isPendingModRemoval,
		queueModRemoval,
	} from "$lib/mods/pendingRemovals.svelte";
	import { installFromRepo } from "$lib/mods/repoInstall";
	import { pickCompatibleInstance } from "$lib/mods/ui.svelte";
	import { m } from "$lib/paraglide/messages";
	import { createRepoCatalogQuery, createRepoTagsQuery } from "$lib/queries/repo";
	import { allInstances } from "$lib/stores/instance.svelte";
	import { addToast } from "$lib/stores/ui.svelte";
	import { compareVersions, downloadablePatches } from "$lib/utils/versions";
	import RepoModRow from "./RepoModRow.svelte";
	import RepoSortMenu from "./RepoSortMenu.svelte";
	import type { BrowseFilter } from "$lib/mods/browse.svelte";
	import type { RepoMod } from "$lib/queries/repo";

	interface Props {
		/** Target instance path; omitted in general Browse mode (prompts for an instance on install). */
		gamePath?: string;
		/** Fixed instance patch; omitted in general Browse mode. */
		patch?: string;
		/** Optional user-selected patch filter in general Browse mode. */
		selectedPatch?: string;
		installed?: ModRecord[];
		isRunning?: boolean;
		scrollElement: HTMLDivElement | null;
		onOpenDetails: (modId: string) => void;
	}

	let {
		gamePath,
		patch,
		selectedPatch = $bindable(undefined),
		installed = [],
		isRunning = false,
		scrollElement,
		onOpenDetails,
	}: Props = $props();

	const isGeneral = $derived(!gamePath);
	const effectivePatch = $derived(patch ?? selectedPatch);
	const effectiveFilter = $derived<BrowseFilter>(
		isGeneral ? { ...f, compatibleOnly: !!effectivePatch, hideInstalled: false } : f,
	);

	const catalogQuery = createRepoCatalogQuery(() => f.sort);
	const tagsQuery = createRepoTagsQuery();

	let filtersOpen = $state(false);
	let searchInput = $state<HTMLInputElement | null>(null);
	let listEl = $state<HTMLUListElement | null>(null);
	let scrollMargin = $state(0);

	const catalog = $derived(catalogQuery.data ?? []);
	const installedById = $derived(
		new Map(
			installed
				.filter((mod) => !gamePath || !isPendingModRemoval(gamePath, mod.Id))
				.map((mod) => [mod.Id, mod]),
		),
	);
	const ctx = $derived({ patch: effectivePatch, installed: new Set(installedById.keys()) });
	const shown = $derived(catalog.filter((mod) => matches(mod, effectiveFilter, ctx)));

	const installedPatches = $derived.by(() => {
		const seen = new Set<string>();
		const list: string[] = [];
		for (const inst of allInstances.value) {
			if (inst.version && !seen.has(inst.version)) {
				seen.add(inst.version);
				list.push(inst.version);
			}
		}
		return list;
	});
	const otherPatchOptions = $derived(
		downloadablePatches
			.map((p) => p.version)
			.filter((v) => !installedPatches.includes(v))
			.sort((a, b) => compareVersions(b, a)),
	);

	const virtualizer = createVirtualizer<HTMLDivElement, HTMLLIElement>({
		count: 0,
		getScrollElement: () => scrollElement,
		estimateSize: () => 106,
		overscan: 3,
		scrollMargin: 0,
		getItemKey: (index) => shown[index]?.id ?? index,
	});

	function readMargin() {
		if (!scrollElement || !listEl) return scrollMargin;
		const next = Math.max(
			0,
			Math.round(
				listEl.getBoundingClientRect().top -
					scrollElement.getBoundingClientRect().top +
					scrollElement.scrollTop,
			),
		);
		if (next !== scrollMargin) scrollMargin = next;
		return next;
	}

	$effect(() => {
		const el = scrollElement;
		const items = shown;
		const margin = readMargin();
		untrack(() => $virtualizer).setOptions({
			count: items.length,
			getScrollElement: () => el,
			scrollMargin: margin,
			getItemKey: (index) => items[index]?.id ?? index,
		});
	});

	$effect(() => {
		const scroller = scrollElement;
		const list = listEl;
		void filtersOpen;
		void active.length;
		void shown.length;
		readMargin();
		if (!scroller || !list) return;
		let lastWidth = list.clientWidth;
		const observer = new ResizeObserver(() => {
			readMargin();
			if (list.clientWidth !== lastWidth) {
				lastWidth = list.clientWidth;
				untrack(() => $virtualizer).measure();
			}
		});
		observer.observe(list);
		observer.observe(scroller);
		return () => observer.disconnect();
	});

	function measureRow(node: HTMLLIElement, _index: number) {
		const measure = () => untrack(() => $virtualizer).measureElement(node);
		measure();
		return { update: measure };
	}

	const virtualItems = $derived($virtualizer.getVirtualItems());
	const totalSize = $derived($virtualizer.getTotalSize());
	const kindCounts = $derived.by(() => {
		const counts = { all: 0, assets: 0, scripts: 0, native: 0 };
		const withoutKind: BrowseFilter = { ...effectiveFilter, kind: null };
		for (const mod of catalog) {
			if (!matches(mod, withoutKind, ctx)) continue;
			counts.all++;
			counts[mod.kind]++;
		}
		return counts;
	});
	// Shown again by turning the patch filter off; the hint below the list says so.
	const otherPatches = $derived(
		effectiveFilter.compatibleOnly && effectivePatch
			? catalog.filter(
					(mod) =>
						!compatibleWith(mod, effectivePatch) &&
						matches(mod, { ...effectiveFilter, compatibleOnly: false }, ctx),
				).length
			: 0,
	);
	const hiddenMemes = $derived(
		!effectiveFilter.showMemes && !isHiddenTag(effectiveFilter.tag)
			? catalog.filter(
					(mod) =>
						isMemeMod(mod) &&
						matches(mod, { ...effectiveFilter, showMemes: true }, ctx),
				).length
			: 0,
	);

	const tags = $derived.by(() => {
		const top = (tagsQuery.data ?? [])
			.filter((t) => !isHiddenTag(t.tag))
			.slice(0, 16)
			.map((t) => t.tag);
		return f.tag && !top.includes(f.tag) ? [f.tag, ...top] : top;
	});
	const active = $derived(
		[
			f.q.trim() && { label: `“${f.q.trim()}”`, clear: () => (f.q = "") },
			isGeneral &&
				selectedPatch && {
					label: m.repo_patch({ patch: selectedPatch }),
					clear: () => (selectedPatch = undefined),
				},
			f.featuredOnly && {
				label: m.repo_featured(),
				clear: () => (f.featuredOnly = false),
			},
			f.kind && { label: kindLabel(f.kind), clear: () => (f.kind = null) },
			f.tag && { label: `#${f.tag}`, clear: () => (f.tag = null) },
			!isGeneral &&
				f.hideInstalled && {
					label: m.repo_hide_installed(),
					clear: () => (f.hideInstalled = false),
				},
			f.showMemes && {
				label: m.repo_show_memes(),
				clear: () => (f.showMemes = false),
			},
		].filter((a) => !!a),
	);

	function clearAllFilters() {
		clearBrowseFilters();
		if (isGeneral) selectedPatch = undefined;
	}

	const pendingByMod = $derived(
		new Map(
			pendingInstalls.value
				.filter((p) => p.modId && (!gamePath || p.gamePath === gamePath))
				.map((p) => [p.modId!, p] as const),
		),
	);

	// Mods waiting in the install queue for the game to close.
	const queuedByMod = $derived(
		new Map(
			installQueue.value
				.filter((q) => q.modId && (!gamePath || q.gamePath === gamePath))
				.map((q) => [q.modId!, q] as const),
		),
	);

	async function install(mod: RepoMod) {
		const latest = mod.latest;
		if (!latest || pendingByMod.has(mod.id)) return;
		let targetPath = gamePath;
		if (!targetPath) {
			const target = await pickCompatibleInstance({ compat: latest.compat });
			if (!target) return;
			targetPath = target.path;
		}
		await flushPendingModRemovals(targetPath);
		void installFromRepo(targetPath, mod.id, latest.version, mod.name, {
			replace: !isGeneral && installedById.has(mod.id),
			sha256: latest.sha256,
		});
	}

	function uninstall(mod: RepoMod) {
		if (!gamePath) return;
		const record = installedById.get(mod.id);
		if (!record) return;
		queueModRemoval(gamePath, record);
	}

	async function handleOpenFolder(mod: RepoMod) {
		if (!gamePath) return;
		const record = installedById.get(mod.id);
		if (!record) return;
		try {
			await openModFolder(gamePath, record);
		} catch (error) {
			addToast({
				message: `${mod.name}: ${error instanceof Error ? error.message : String(error)}`,
				tone: "error",
			});
		}
	}

	const kindIcon = { assets: FileBoxIcon, scripts: CodeXmlIcon, native: CpuIcon } as const;

	function onWindowKey(e: KeyboardEvent) {
		if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
			e.preventDefault();
			searchInput?.focus();
			searchInput?.select();
		}
	}

	function onSearchKey(e: KeyboardEvent) {
		if (e.key === "Escape" && f.q) {
			e.preventDefault();
			f.q = "";
		}
	}
</script>

<svelte:window onkeydown={onWindowKey} />

<!-- Plain buttons rather than daisyUI's menu, whose press flash is the theme's near-black neutral. -->
{#snippet kindItem(
	kind: BrowseFilter["kind"],
	icon: IconData,
	label: string,
	hint: string | undefined,
)}
	{@const active = f.kind === kind}
	<button
		class="rounded-field flex cursor-pointer items-center gap-2 px-2 py-1.5 text-left text-sm transition-colors {active
			? 'bg-base-content/10 font-semibold'
			: 'hover:bg-base-content/5'}"
		aria-pressed={active}
		title={hint}
		onclick={() => (f.kind = kind)}
	>
		<Icon {icon} size={14} class="shrink-0" />
		{label}
		<span class="ml-auto font-normal tabular-nums opacity-60"
			>{kind === null ? kindCounts.all : kindCounts[kind]}</span
		>
	</button>
{/snippet}

<div class="@container">
	<div class="grid gap-x-6 gap-y-3 @3xl:grid-cols-[200px_minmax(0,1fr)]">
		<form
			class="flex items-center gap-2 @3xl:col-start-2"
			role="search"
			onsubmit={(e) => e.preventDefault()}
		>
			<button
				type="button"
				class="btn btn-sm btn-square relative @3xl:hidden"
				class:btn-active={filtersOpen}
				aria-label={m.repo_filters()}
				title={m.repo_filters()}
				aria-expanded={filtersOpen}
				onclick={() => (filtersOpen = !filtersOpen)}
			>
				<Icon icon={SlidersHorizontalIcon} size={14} />
				{#if active.length > 0}
					<span class="badge badge-primary badge-xs absolute -top-1.5 -right-1.5"
						>{active.length}</span
					>
				{/if}
			</button>
			<label class="input input-sm min-w-0 flex-1">
				<Icon icon={SearchIcon} size={14} class="opacity-50" />
				<input
					type="search"
					class="grow"
					placeholder={m.repo_search_placeholder()}
					aria-label={m.common_search()}
					bind:this={searchInput}
					bind:value={f.q}
					onkeydown={onSearchKey}
				/>
			</label>
			<RepoSortMenu bind:value={f.sort} />
		</form>

		<!-- Beside the list when there is room, behind the Filters button otherwise -->
		<aside
			class={[
				"flex flex-col gap-5 @3xl:sticky @3xl:top-6 @3xl:col-start-1 @3xl:row-span-2 @3xl:row-start-1 @3xl:self-start",
				"@max-3xl:bg-base-200 @max-3xl:border-base-300 @max-3xl:rounded-box @max-3xl:border @max-3xl:p-3",
				!filtersOpen && "@max-3xl:hidden",
			]}
		>
			<div class="flex flex-col gap-0.5" role="group" aria-label={m.repo_kind()}>
				<span class="text-base-content/60 px-2 pb-1 text-xs font-semibold"
					>{m.instance_browse()}</span
				>
				{@render kindItem(null, LayersIcon, m.repo_all_mods(), undefined)}
				{#each kinds as kind (kind)}
					{@render kindItem(kind, kindIcon[kind], kindLabel(kind), kindHint(kind))}
				{/each}
			</div>

			<div class="flex flex-col gap-0.5" role="group" aria-label={m.repo_catalog()}>
				<span class="text-base-content/60 px-2 pb-1 text-xs font-semibold"
					>{m.repo_catalog()}</span
				>
				<label
					class="rounded-field flex cursor-pointer items-center gap-2 px-2 py-1.5 text-sm transition-colors {f.featuredOnly
						? 'bg-base-content/10 font-semibold'
						: 'hover:bg-base-content/5'}"
					title={m.repo_featured_hint()}
				>
					<Icon
						icon={StarIcon}
						size={14}
						class="shrink-0 {f.featuredOnly ? 'text-warning fill-current' : ''}"
					/>
					<span class="min-w-0 flex-1 truncate">{m.repo_featured()}</span>
					<input
						type="checkbox"
						class="toggle toggle-xs toggle-warning shrink-0"
						bind:checked={f.featuredOnly}
					/>
				</label>
				<label
					class="rounded-field flex cursor-pointer items-center gap-2 px-2 py-1.5 text-sm transition-colors {f.showMemes
						? 'bg-base-content/10 font-semibold'
						: 'hover:bg-base-content/5'}"
				>
					<Icon icon={SmileIcon} size={14} class="shrink-0" />
					<span class="min-w-0 flex-1 truncate">{m.repo_show_memes()}</span>
					<input
						type="checkbox"
						class="toggle toggle-xs toggle-primary shrink-0"
						bind:checked={f.showMemes}
					/>
				</label>
			</div>

			<div class="flex flex-col gap-2 px-2">
				<span class="text-base-content/60 text-xs font-semibold">{m.repo_show()}</span>
				{#if isGeneral}
					<label class="flex flex-col gap-1.5">
						<span class="text-base-content/70 text-xs">{m.browse_patch_label()}</span>
						<select
							class="select select-xs w-full"
							value={selectedPatch ?? ""}
							onchange={(e) => (selectedPatch = e.currentTarget.value || undefined)}
						>
							<option value="">{m.browse_all_patches()}</option>
							{#each installedPatches as v (v)}
								<option value={v}>{v}</option>
							{/each}
							{#if installedPatches.length > 0 && otherPatchOptions.length > 0}
								<option disabled>──────────</option>
							{/if}
							{#each otherPatchOptions as v (v)}
								<option value={v}>{v}</option>
							{/each}
						</select>
					</label>
				{:else}
					{#if patch}
						<label
							class="flex cursor-pointer items-center justify-between gap-2 text-sm"
						>
							{m.repo_only_compatible({ patch })}
							<input
								type="checkbox"
								class="toggle toggle-xs toggle-primary"
								bind:checked={f.compatibleOnly}
							/>
						</label>
					{/if}
					<label class="flex cursor-pointer items-center justify-between gap-2 text-sm">
						{m.repo_hide_installed()}
						<input
							type="checkbox"
							class="toggle toggle-xs toggle-primary"
							bind:checked={f.hideInstalled}
						/>
					</label>
				{/if}
			</div>

			{#if tags.length > 0}
				<div class="flex flex-col gap-1.5">
					<span class="text-base-content/60 px-2 text-xs font-semibold"
						>{m.repo_tags()}</span
					>
					<div class="flex flex-wrap gap-1">
						{#each tags as tag (tag)}
							<button
								class="badge badge-sm cursor-pointer {f.tag === tag
									? 'badge-primary'
									: 'badge-ghost hover:bg-base-300'}"
								aria-pressed={f.tag === tag}
								onclick={() => (f.tag = f.tag === tag ? null : tag)}>{tag}</button
							>
						{/each}
					</div>
				</div>
			{/if}
		</aside>

		<div class="min-w-0 @3xl:col-start-2">
			<div class="mb-3 flex min-h-6 flex-wrap items-center gap-2 text-sm">
				<h2 class="font-semibold">{f.kind ? kindLabel(f.kind) : m.repo_all_mods()}</h2>
				{#if catalogQuery.data}
					<span class="text-base-content/60 tabular-nums">{shown.length}</span>
				{/if}
				{#each active as a (a.label)}
					<button
						class="badge badge-primary badge-sm cursor-pointer gap-1"
						onclick={a.clear}
					>
						{a.label}
						<Icon icon={Cancel01Icon} size={10} />
					</button>
				{/each}
				{#if catalogQuery.isFetching && catalogQuery.data}
					<span class="loading loading-spinner loading-xs ml-auto opacity-50"></span>
				{/if}
			</div>

			{#if catalogQuery.isError && !catalogQuery.data}
				<div
					class="text-base-content/60 flex flex-col items-center gap-3 py-20 text-center"
				>
					<Icon icon={SearchXIcon} size={40} />
					<p>{m.repo_unreachable()}</p>
					<button class="btn btn-sm" onclick={() => catalogQuery.refetch()}>
						<Icon icon={RefreshCwIcon} size={14} />
						{m.common_retry()}
					</button>
				</div>
			{:else if !catalogQuery.data}
				<ul
					data-panel
					class="bg-base-200 border-base-300 rounded-box divide-base-300 divide-y border"
					aria-busy="true"
				>
					{#each { length: 6 } as _, i (i)}
						<li class="flex items-center gap-4 p-3">
							<div
								class="bg-base-300 rounded-field loading-shimmer aspect-video w-36 shrink-0"
							></div>
							<div class="flex flex-1 flex-col gap-2">
								<div class="bg-base-300 loading-shimmer h-4 w-48 rounded"></div>
								<div class="bg-base-300 loading-shimmer h-3 w-3/4 rounded"></div>
								<div class="bg-base-300 loading-shimmer h-3 w-40 rounded"></div>
							</div>
						</li>
					{/each}
				</ul>
			{:else if shown.length === 0}
				<div
					class="text-base-content/60 flex flex-col items-center gap-2 py-20 text-center"
				>
					<Icon icon={SearchXIcon} size={40} />
					<p>{m.repo_no_results()}</p>
					<div class="flex flex-wrap items-center justify-center gap-4">
						{#if hiddenMemes > 0}
							<button class="link link-primary" onclick={() => (f.showMemes = true)}>
								{m.repo_memes_show({ count: hiddenMemes })}
							</button>
						{/if}
						{#if otherPatches > 0}
							<button
								class="link"
								onclick={() =>
									isGeneral
										? (selectedPatch = undefined)
										: (f.compatibleOnly = false)}
							>
								{m.repo_other_patches_show({ count: otherPatches })}
							</button>
						{/if}
						{#if active.length > 0}
							<button class="link" onclick={clearAllFilters}>
								{m.repo_clear_filters()}
							</button>
						{/if}
					</div>
				</div>
			{:else}
				<ul
					bind:this={listEl}
					data-panel
					class="bg-base-200 border-base-300 rounded-box relative overflow-hidden border"
					style:height="{totalSize}px"
				>
					{#each virtualItems as virtualRow (virtualRow.key)}
						{@const mod = shown[virtualRow.index]}
						{#if mod}
							<li
								data-index={virtualRow.index}
								use:measureRow={virtualRow.index}
								class={[
									"absolute top-0 left-0 w-full",
									virtualRow.index > 0 && "border-base-300 border-t",
								]}
								style:transform="translateY({virtualRow.start - scrollMargin}px)"
							>
								<RepoModRow
									{mod}
									installedVersion={isGeneral
										? undefined
										: installedById.get(mod.id)?.Version}
									patch={effectivePatch}
									pending={pendingByMod.get(mod.id)}
									queuedVersion={queuedByMod.get(mod.id)?.version}
									{isRunning}
									onInstall={install}
									onUninstall={uninstall}
									onOpen={onOpenDetails}
									onOpenFolder={isGeneral ? undefined : handleOpenFolder}
								/>
							</li>
						{/if}
					{/each}
				</ul>
				{#if otherPatches > 0}
					<p class="text-base-content/60 mt-3 text-center text-xs">
						{m.repo_other_patches_hidden({
							count: otherPatches,
							patch: effectivePatch ?? "",
						})}
						<button
							class="link"
							onclick={() =>
								isGeneral
									? (selectedPatch = undefined)
									: (f.compatibleOnly = false)}
						>
							{m.repo_show_them()}
						</button>
					</p>
				{/if}
				{#if hiddenMemes > 0}
					<p class="text-base-content/60 mt-2 text-center text-xs">
						{m.repo_memes_hidden({ count: hiddenMemes })}
						<button class="link" onclick={() => (f.showMemes = true)}>
							{m.repo_show_them()}
						</button>
					</p>
				{/if}
			{/if}
		</div>
	</div>
</div>
