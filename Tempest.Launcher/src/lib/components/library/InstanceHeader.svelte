<script lang="ts" generics="T extends string">
	import {
		BookOpenIcon,
		ClockIcon,
		CloudDownloadIcon,
		PlayIcon,
		SettingsIcon,
		SquareIcon,
		TrashIcon,
	} from "@hugeicons/core-free-icons";
	import { Tabs } from "bits-ui";
	import Icon from "$lib/components/ui/Icon.svelte";
	import { deleteInstance } from "$lib/core/instance-delete";
	import { activePreset } from "$lib/core/presets";
	import {
		cancelScheduledLaunch,
		isInstanceMigrating,
		isLaunchScheduled,
	} from "$lib/mods/launch.svelte";
	import { relativeDate } from "$lib/mods/listing";
	import { m } from "$lib/paraglide/messages";
	import { createKillGameMutation, createLaunchGameMutation } from "$lib/queries/core";
	import { processesList } from "$lib/stores/processes.svelte";
	import { addToast } from "$lib/stores/ui.svelte";
	import { getInstanceColor } from "$lib/utils/color";
	import { loadingScreensOf, patchSummary, wikiUrlOf } from "$lib/utils/versions";
	import DeleteInstanceDialog from "./DeleteInstanceDialog.svelte";
	import InstanceMenu from "./InstanceMenu.svelte";
	import InstanceName from "./InstanceName.svelte";
	import InstanceQuickSettings from "./InstanceQuickSettings.svelte";
	import InstanceSessionControls from "./InstanceSessionControls.svelte";
	import PatchBanner from "./PatchBanner.svelte";
	import type { Instance } from "$lib/types/instance";
	import type { Snippet } from "svelte";

	interface Props<Tab> {
		instance: Instance;
		tabs: { name: string; value: Tab; count?: number; onprefetch?: () => void }[];
		activeTab: Tab;
		/** The open tab's own controls, on the tabs' row */
		actions?: Snippet;
	}

	let { instance, tabs, activeTab = $bindable(), actions }: Props<T> = $props();

	let showDelete = $state(false);

	const phase = $derived(instance.state.type);
	const wikiUrl = $derived(wikiUrlOf(instance.version));

	// One of the patch's loading screens, the same one on every visit, as the instance's banner
	const art = $derived.by(() => {
		const pool = loadingScreensOf(instance.version);
		let hash = 0;
		for (const char of instance.id) hash = (hash * 31 + char.charCodeAt(0)) | 0;
		return pool[Math.abs(hash) % pool.length];
	});

	const windows = $derived(processesList.value.filter((p) => p.instance.id === instance.id));
	const running = $derived(windows.length > 0);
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
		if (selectedPreset) return selectedPreset.title || m.instance_preset_untitled();
		return m.common_play();
	});

	function toggle() {
		if (cancelScheduledLaunch(instance.id)) return;
		const target = instance;
		const stopping = running;
		(stopping ? kill : launch).mutate(target, {
			onError: (error) =>
				addToast({
					title: stopping
						? m.library_stop_failed({ name: target.label })
						: m.library_launch_failed({ name: target.label }),
					message: error.message,
					tone: "error",
				}),
		});
	}

	const formatTime = (timestamp: number) =>
		new Date(timestamp).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

	// The website's secondary hero button, solid enough to read over the art
	const secondary = "btn border-base-content/10 bg-base-100/60 hover:bg-base-100";
</script>

<!-- After the mod website's mod page: the instance on its banner, Play on the right, what it
     launches with below, then the tabs.
     Keeps the scrollbar's gutter like the tabs' content below, so both share one right edge. -->
<header class="shrink-0 [scrollbar-gutter:stable] overflow-hidden px-4 pt-4">
	<section class="rounded-box border-base-300 bg-base-200 @container overflow-hidden border">
		<div class="relative isolate flex items-center gap-4 overflow-hidden px-4 py-3">
			{#if art}
				<img
					src={art}
					alt=""
					draggable="false"
					class="pointer-events-none absolute inset-0 -z-10 size-full object-cover select-none"
				/>
			{/if}
			<!-- Keeps the text and the buttons readable over any art, in any theme -->
			<div
				class="from-base-200 via-base-200/80 to-base-200/20 absolute inset-0 -z-10 bg-linear-to-r from-20% via-50%"
			></div>

			<PatchBanner
				version={instance.version}
				color={getInstanceColor(instance)}
				class="rounded-field hidden w-48 shrink-0 shadow-lg @3xl:block"
			/>
			<div class="min-w-0 flex-1">
				<InstanceName {instance} />
				<div
					class="text-base-content/60 flex items-center gap-x-3 overflow-hidden text-xs whitespace-nowrap"
				>
					<p class="text-base-content/70 flex min-w-0 text-sm">
						{#if wikiUrl}
							<a
								href={wikiUrl}
								class="hover:text-base-content flex min-w-0 items-center gap-1.5 hover:underline"
								title={m.instancemenu_open_wiki()}
							>
								<span class="truncate">{patchSummary(instance)}</span>
								<Icon icon={BookOpenIcon} size={14} class="shrink-0" />
							</a>
						{:else}
							<span class="truncate">{patchSummary(instance)}</span>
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
					{#if running}
						<span class="text-success flex items-center gap-1">
							<Icon icon={ClockIcon} size={12} />
							{m.library_playing_since({
								time: formatTime(Math.min(...windows.map((w) => w.startedAt))),
							})}
						</span>
					{:else if instance.lastPlayedAt}
						<span
							class="flex items-center gap-1"
							title={new Date(instance.lastPlayedAt).toLocaleString()}
						>
							<Icon icon={ClockIcon} size={12} />
							{m.library_played({
								when: relativeDate(new Date(instance.lastPlayedAt).toISOString()),
							})}
						</span>
					{/if}
				</div>
			</div>
			<div class="flex shrink-0 items-center gap-2">
				<InstanceSessionControls {instance} {busy} variant="header" />
				<button
					data-controller-play
					class="btn min-w-32"
					class:btn-success={!running}
					class:btn-error={running}
					disabled={migrating ||
						(!scheduled && (busy || (!running && phase !== "prepared")))}
					aria-busy={busy || migrating}
					title={migrating
						? m.launch_blocked_migrating()
						: scheduled
							? m.common_cancel_scheduled_launch()
							: undefined}
					onclick={toggle}
				>
					{#if migrating}
						<span class="loading loading-spinner loading-xs"></span>
					{:else if scheduled}
						<Icon icon={SquareIcon} size={16} />
					{:else if busy}
						<span class="loading loading-spinner loading-xs"></span>
					{:else if running}
						<Icon icon={SquareIcon} size={16} />
					{:else}
						<Icon icon={PlayIcon} size={16} />
					{/if}
					<span class="max-w-40 truncate">{playLabel}</span>
				</button>
				<InstanceMenu {instance} compact triggerClass="{secondary} btn-square" />
				<button
					class="{secondary} btn-square text-error"
					title={m.instancemenu_delete_instance()}
					aria-label={m.instancemenu_delete_instance()}
					onclick={() => (showDelete = true)}
				>
					<Icon icon={TrashIcon} size={16} />
				</button>
			</div>
		</div>
		<div class="border-base-300 border-t px-2 py-1.5">
			<InstanceQuickSettings {instance} isRunning={running} />
		</div>
	</section>

	<div class="mt-1 flex items-center gap-2">
		<Tabs.Root value={activeTab} onValueChange={(value) => (activeTab = value as T)}>
			<Tabs.List class="tabs tabs-border">
				{#each tabs as tab (tab.value)}
					<Tabs.Trigger
						value={tab.value}
						class="tab data-[state=active]:tab-active gap-1.5"
						onpointerenter={tab.onprefetch}
						onfocus={tab.onprefetch}
					>
						{tab.name}
						{#if tab.count !== undefined}
							<span class="text-base-content/50 text-xs tabular-nums"
								>{tab.count}</span
							>
						{/if}
					</Tabs.Trigger>
				{/each}
			</Tabs.List>
		</Tabs.Root>
		{#if actions}
			<div class="ml-auto flex min-w-0 items-center gap-2">{@render actions()}</div>
		{/if}
	</div>
</header>

<DeleteInstanceDialog
	bind:open={showDelete}
	{instance}
	onconfirm={(mode) => deleteInstance(instance, mode)}
/>
