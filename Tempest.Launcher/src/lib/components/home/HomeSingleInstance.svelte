<script lang="ts">
	import { goto } from "$app/navigation";
	import {
		ArrowRightIcon,
		BookOpenIcon,
		CircleArrowUpIcon,
		ClockIcon,
		CloudDownloadIcon,
		GaugeIcon,
		PlayIcon,
		RotateCcwIcon,
		SquareIcon,
	} from "@hugeicons/core-free-icons";
	import InstanceMenu from "$lib/components/library/InstanceMenu.svelte";
	import InstanceQuickSettings from "$lib/components/library/InstanceQuickSettings.svelte";
	import InstanceSessionControls from "$lib/components/library/InstanceSessionControls.svelte";
	import PatchBanner from "$lib/components/library/PatchBanner.svelte";
	import InstanceModActions from "$lib/components/mods/InstanceModActions.svelte";
	import InstanceModList from "$lib/components/mods/InstanceModList.svelte";
	import Icon from "$lib/components/ui/Icon.svelte";
	import PaladinsIcon from "$lib/components/ui/PaladinsIcon.svelte";
	import { type ModRecord } from "$lib/core/mods";
	import { activePreset } from "$lib/core/presets";
	import { browseFilter } from "$lib/mods/browse.svelte";
	import {
		cancelScheduledLaunch,
		isInstanceMigrating,
		isLaunchScheduled,
	} from "$lib/mods/launch.svelte";
	import { relativeDate } from "$lib/mods/listing";
	import { isPendingModRemoval, queueModRemoval } from "$lib/mods/pendingRemovals.svelte";
	import { openModUpdates } from "$lib/mods/updates.svelte";
	import { useInstallMods } from "$lib/mods/useInstallMods";
	import { m } from "$lib/paraglide/messages";
	import { createKillGameMutation, createLaunchGameMutation } from "$lib/queries/core";
	import { createModsQuery } from "$lib/queries/mods";
	import { createRepoUpdatesQuery, prefetchRepoDiscover, updatableMods } from "$lib/queries/repo";
	import { restoreQueue } from "$lib/rigby/restore-queue";
	import { queueItems } from "$lib/rigby/stores.svelte";
	import { processesList } from "$lib/stores/processes.svelte";
	import { addToast } from "$lib/stores/ui.svelte";
	import { getContrastColor, getInstanceColor } from "$lib/utils/color";
	import { gameFolderOf } from "$lib/utils/gameFolder";
	import { loadingScreensOf, patchBannerOf, patchSummary, wikiUrlOf } from "$lib/utils/versions";
	import type { Instance } from "$lib/types/instance";

	interface Props {
		instance: Instance;
	}

	let { instance }: Props = $props();

	const phase = $derived(instance.state.type);
	const playable = $derived(phase === "prepared");
	const href = $derived(playable ? `/instance/${instance.id}` : "/downloads");
	const color = $derived(getInstanceColor(instance));
	const contrast = $derived(getContrastColor(color));
	const summary = $derived(patchSummary(instance));
	const wikiUrl = $derived(wikiUrlOf(instance.version));
	const gameFolder = $derived(gameFolderOf(instance.path));

	$effect(() => {
		if (playable) prefetchRepoDiscover(browseFilter.sort);
	});

	// Deterministic loading screen art matching InstanceHeader.
	const art = $derived.by(() => {
		const pool = loadingScreensOf(instance.version);
		if (pool.length === 0) return patchBannerOf(instance.version);
		let hash = 0;
		for (const char of instance.id) hash = (hash * 31 + char.charCodeAt(0)) | 0;
		return pool[Math.abs(hash) % pool.length];
	});

	const download = $derived(
		queueItems.value.find((item) => item.outDir === gameFolder && item.status !== "complete"),
	);
	const percent = $derived(Math.round(download?.progress?.percent ?? 0));

	const windows = $derived(processesList.value.filter((p) => p.instance.id === instance.id));
	const running = $derived(windows.length > 0);
	const startedAt = $derived(Math.min(...windows.map((w) => w.startedAt)));
	const launch = createLaunchGameMutation();
	const kill = createKillGameMutation();
	const busy = $derived(launch.isPending || kill.isPending);
	const scheduled = $derived(isLaunchScheduled(instance.id));
	const migrating = $derived(isInstanceMigrating(instance.path));
	const selectedPreset = $derived(activePreset(instance));

	const playLabel = $derived.by(() => {
		if (migrating) return m.common_migrating();
		if (scheduled) return m.common_waiting_for_mods();
		if (launch.isPending) return m.common_launching();
		if (kill.isPending) return m.common_stopping_label();
		if (running) return windows.length > 1 ? m.sessions_stop_all() : m.common_stop();
		if (phase === "paused") return m.library_resume();
		if (download?.status === "error") return m.common_retry();
		if (phase === "downloading") {
			return download?.status === "running" ? `${percent}%` : m.library_badge_queued();
		}
		if (selectedPreset) return selectedPreset.title || m.instance_preset_untitled();
		return m.common_play();
	});

	const showSpinner = $derived(
		migrating || busy || (phase === "downloading" && download?.status !== "error"),
	);

	function runAction() {
		if (playable) {
			if (cancelScheduledLaunch(instance.id)) return;
			const stopping = running;
			(stopping ? kill : launch).mutate(instance, {
				onError: (error) =>
					addToast({
						title: stopping
							? m.library_stop_failed({ name: instance.label })
							: m.library_launch_failed({ name: instance.label }),
						message: error.message,
						tone: "error",
					}),
			});
		} else if (phase === "paused" && download) {
			void restoreQueue.resume(download.id);
		} else if (download?.status === "error") {
			void restoreQueue.retry(download.id);
		}
	}

	const formatTime = (timestamp: number) =>
		new Date(timestamp).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

	// ---- Installed mods (same InstanceModList component as instance page) ----

	const { installMods: handleInstallMod } = useInstallMods(() => instance.path);
	const modsQuery = createModsQuery(() => (playable ? instance.path : ""));
	const modsList = $derived(
		(modsQuery.data ?? []).filter((mod) => !isPendingModRemoval(instance.path, mod.Id)),
	);
	const enabledCount = $derived(modsList.filter((mod) => mod.Enabled).length);
	let isRefreshingMods = $state(false);
	let modSearch = $state("");

	const updatesQuery = createRepoUpdatesQuery(() => ({
		patch: instance.version ?? "",
		mods: updatableMods(modsList),
	}));
	const updates = $derived(new Map((updatesQuery.data ?? []).map((u) => [u.id, u])));
	const updateCount = $derived([...updates.values()].filter((u) => u.updateAvailable).length);

	function openModPage(modId: string, tab: "readme" | "versions" = "readme") {
		const params = new URLSearchParams({ instance: instance.id });
		if (tab !== "readme") params.set("tab", tab);
		void goto(`/browse/${encodeURIComponent(modId)}?${params}`);
	}

	function handleOpenFiles(mod: ModRecord) {
		openModPage(mod.Id);
	}

	function handleRemoveMod(modName: string) {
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

	const secondary = "btn border-base-content/10 bg-base-100/60 hover:bg-base-100";
</script>

<div class="flex flex-col gap-4">
	<!-- Mini instance hero mirroring InstanceHeader -->
	<section
		data-panel
		class="rounded-box border-base-300 bg-base-200 @container overflow-hidden border"
	>
		<div class="relative isolate flex flex-wrap items-center gap-4 overflow-hidden px-4 py-4">
			{#if art}
				<img
					src={art}
					alt=""
					draggable="false"
					class="pointer-events-none absolute inset-0 -z-10 size-full object-cover select-none"
					class:opacity-50={!playable}
				/>
			{:else}
				<div
					class="pointer-events-none absolute inset-0 -z-10 flex items-center justify-end p-6 opacity-20"
					style="background-color: {color};"
				>
					<PaladinsIcon size={72} color={contrast} />
				</div>
			{/if}
			<div
				class="from-base-200 via-base-200/80 to-base-200/20 pointer-events-none absolute inset-0 -z-10 bg-linear-to-r from-20% via-50%"
			></div>

			<PatchBanner
				version={instance.version}
				{color}
				class="rounded-field hidden w-36 shrink-0 shadow-lg @xl:block"
			/>

			<div class="min-w-0 flex-1">
				<a
					{href}
					class="text-base-content block truncate text-xl leading-tight font-bold tracking-tight hover:underline"
				>
					{instance.label}
				</a>
				<div
					class="text-base-content/65 mt-0.5 flex flex-wrap items-center gap-x-3 gap-y-0.5 text-xs"
				>
					<p class="text-base-content/75 flex min-w-0 text-sm">
						{#if wikiUrl}
							<a
								href={wikiUrl}
								class="hover:text-base-content flex min-w-0 items-center gap-1.5 hover:underline"
								title={m.instancemenu_open_wiki()}
							>
								<span class="truncate">{summary}</span>
								<Icon icon={BookOpenIcon} size={14} class="shrink-0" />
							</a>
						{:else}
							<span class="truncate">{summary}</span>
						{/if}
					</p>
					{#if phase === "downloading" || phase === "paused"}
						<a
							href="/downloads"
							class="text-primary flex items-center gap-1 hover:underline"
						>
							<Icon icon={CloudDownloadIcon} size={12} />
							{phase === "paused" ? m.common_paused() : m.common_downloading()}
						</a>
					{/if}
					{#if playable}
						{#if running}
							<span class="text-success flex items-center gap-1 font-medium">
								<Icon icon={ClockIcon} size={12} />
								{m.library_playing_since({ time: formatTime(startedAt) })}
							</span>
						{:else if instance.lastPlayedAt}
							<span
								class="flex items-center gap-1"
								title={new Date(instance.lastPlayedAt).toLocaleString()}
							>
								<Icon icon={ClockIcon} size={12} />
								{m.library_played({
									when: relativeDate(
										new Date(instance.lastPlayedAt).toISOString(),
									),
								})}
							</span>
						{:else}
							<span class="flex items-center gap-1">
								<Icon icon={ClockIcon} size={12} />
								{m.home_not_played()}
							</span>
						{/if}
					{:else if download?.status === "running" && download.progress}
						<span class="text-primary flex items-center gap-1 tabular-nums">
							<Icon icon={GaugeIcon} size={12} />
							{Math.round(download.progress.bytesPerSecond / 1024 / 1024)} MB/s
						</span>
					{:else if download?.status === "pending"}
						<span>{m.common_waiting_in_queue()}</span>
					{:else if download?.status === "error" && download.error}
						<span class="text-error truncate" title={download.error}>
							{download.error}
						</span>
					{/if}
				</div>
			</div>

			<div class="flex shrink-0 items-center gap-2">
				{#if running && playable}
					<InstanceSessionControls {instance} {busy} variant="header" />
				{/if}
				<button
					type="button"
					data-controller-play
					class={[
						"btn min-w-28",
						running
							? "btn-error"
							: playable
								? "btn-success"
								: phase === "paused"
									? "btn-warning"
									: download?.status === "error"
										? "btn-error"
										: "btn-disabled",
					]}
					disabled={showSpinner && !scheduled}
					aria-busy={busy || migrating}
					title={migrating
						? m.launch_blocked_migrating()
						: scheduled
							? m.common_cancel_scheduled_launch()
							: undefined}
					onclick={runAction}
				>
					{#if showSpinner && !scheduled}
						<span class="loading loading-spinner loading-xs"></span>
					{:else if running || scheduled}
						<Icon icon={SquareIcon} size={16} />
					{:else if download?.status === "error"}
						<Icon icon={RotateCcwIcon} size={16} />
					{:else}
						<Icon icon={PlayIcon} size={16} />
					{/if}
					<span class="max-w-36 truncate tabular-nums">{playLabel}</span>
				</button>
				<InstanceMenu {instance} compact triggerClass="{secondary} btn-square" />
			</div>
		</div>

		{#if playable}
			<div class="border-base-300 border-t px-2 py-1.5">
				<InstanceQuickSettings {instance} isRunning={running} showPlatformAndArgs={false} />
			</div>
		{:else if phase === "downloading"}
			<div class="bg-base-300/70 h-[3px] w-full">
				<div
					class="bg-primary h-full transition-all duration-300"
					style:width={`${Math.max(4, percent)}%`}
				></div>
			</div>
		{/if}
	</section>

	<!-- Installed mods using the same InstanceModList (including V3 reordering) -->
	{#if playable}
		<section class="min-w-0">
			<div class="mb-2 flex min-h-6 flex-wrap items-center justify-between gap-2">
				<div class="flex items-center gap-2">
					<h2 class="font-semibold">{m.instance_content()}</h2>
					{#if modsQuery.data}
						<span
							class="text-base-content/50 text-xs tabular-nums"
							title={m.library_mods_enabled({
								enabled: enabledCount,
								count: modsList.length,
							})}
						>
							{modsList.length}
						</span>
					{/if}
					{#if updateCount > 0}
						<button
							type="button"
							class="text-primary flex cursor-pointer items-center gap-1 text-xs whitespace-nowrap hover:underline"
							onclick={() => openModUpdates(instance.path)}
						>
							<Icon icon={CircleArrowUpIcon} size={12} />
							{m.home_updates({ count: updateCount })}
						</button>
					{/if}
				</div>

				<div class="flex min-w-0 items-center gap-2">
					{#if modsList.length > 0}
						<InstanceModActions bind:query={modSearch} />
					{/if}
					<button
						type="button"
						class="btn btn-ghost btn-xs text-base-content/70"
						onclick={() => void goto(`/instance/${instance.id}`)}
					>
						{m.home_open_instance()}
						<Icon icon={ArrowRightIcon} size={12} />
					</button>
				</div>
			</div>

			{#if modsQuery.isPending}
				<div
					data-panel
					class="rounded-box border-base-300 bg-base-200 flex items-center justify-center gap-2 border py-10 text-sm"
				>
					<span class="loading loading-spinner loading-sm opacity-40"></span>
					<span class="text-base-content/60">{m.common_loading()}</span>
				</div>
			{:else}
				<InstanceModList
					mods={modsList}
					gamePath={instance.path}
					bind:query={modSearch}
					isReady={playable}
					isRunning={running}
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
		</section>
	{/if}
</div>
