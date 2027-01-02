<script lang="ts">
	import { goto } from "$app/navigation";
	import {
		ArrowUpRightIcon,
		ClockIcon,
		CpuIcon,
		GaugeIcon,
		PackageIcon,
		PlayIcon,
		RotateCcwIcon,
		ServerIcon,
		SquareIcon,
	} from "@hugeicons/core-free-icons";
	import { type ContextMenuItem } from "$lib/components/ui/ContextMenu.svelte";
	import Icon from "$lib/components/ui/Icon.svelte";
	import PaladinsIcon from "$lib/components/ui/PaladinsIcon.svelte";
	import {
		cancelScheduledLaunch,
		isInstanceMigrating,
		isLaunchScheduled,
	} from "$lib/mods/launch.svelte";
	import { relativeDate } from "$lib/mods/listing";
	import { m } from "$lib/paraglide/messages";
	import { createKillGameMutation, createLaunchGameMutation } from "$lib/queries/core";
	import { restoreQueue } from "$lib/rigby/restore-queue";
	import { queueItems } from "$lib/rigby/stores.svelte";
	import { loginServers } from "$lib/stores/login-servers.svelte";
	import { processesList } from "$lib/stores/processes.svelte";
	import { addToast } from "$lib/stores/ui.svelte";
	import { getContrastColor, getInstanceColor } from "$lib/utils/color";
	import { gameFolderOf } from "$lib/utils/gameFolder";
	import { patchBannerOf, patchSummary } from "$lib/utils/versions";
	import InstanceMenu from "./InstanceMenu.svelte";
	import InstanceSessionControls from "./InstanceSessionControls.svelte";
	import type { ModRecord } from "$lib/core/mods";
	import type { Instance } from "$lib/types/instance";

	interface Props {
		instance: Instance;
		mods?: ModRecord[];
	}

	let { instance, mods }: Props = $props();

	const phase = $derived(instance.state.type);
	const playable = $derived(phase === "prepared");
	const href = $derived(playable ? `/instance/${instance.id}` : "/downloads");
	const color = $derived(getInstanceColor(instance));
	const contrast = $derived(getContrastColor(color));
	const summary = $derived(patchSummary(instance));
	const gameFolder = $derived(gameFolderOf(instance.path));

	const banner = $derived(patchBannerOf(instance.version));

	const server = $derived(
		instance.launchOptions.loginServerId
			? loginServers.value.find((s) => s.id === instance.launchOptions.loginServerId)
			: undefined,
	);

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
	const enabledMods = $derived(mods?.filter((mod) => mod.Enabled).length ?? 0);

	const formatTime = (timestamp: number) =>
		new Date(timestamp).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

	const badge = $derived.by(() => {
		if (running) return { label: m.library_badge_running(), tone: "badge-success" };
		if (phase === "paused") return { label: m.common_paused(), tone: "badge-warning" };
		if (phase !== "downloading") return null;
		if (download?.status === "error") {
			return { label: m.library_badge_failed(), tone: "badge-error" };
		}
		if (download?.status === "running") {
			return { label: m.library_badge_downloading({ percent }), tone: "badge-primary" };
		}
		return { label: m.library_badge_queued(), tone: "badge-ghost" };
	});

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
		return m.common_play();
	});

	let loadedSrc = $state<string>();
	let failedSrc = $state<string>();
	function watchImage(img: HTMLImageElement) {
		if (img.complete && img.naturalWidth > 0) loadedSrc = img.getAttribute("src") ?? undefined;
	}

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

	function handleAction(event: MouseEvent) {
		event.stopPropagation();
		event.preventDefault();
		runAction();
	}

	const canRunAction = $derived(
		playable || (phase === "paused" && !!download) || download?.status === "error",
	);
	const showSpinner = $derived(
		migrating || busy || (phase === "downloading" && download?.status !== "error"),
	);
	const actionAriaLabel = $derived(
		running
			? windows.length > 1
				? m.sessions_stop_all()
				: m.common_stop()
			: phase === "paused"
				? m.library_resume()
				: download?.status === "error"
					? m.common_retry()
					: m.common_play(),
	);

	const contextLeadingItems = $derived.by((): ContextMenuItem[] => {
		const items: ContextMenuItem[] = [];
		if (canRunAction) {
			items.push({
				label: actionAriaLabel,
				icon:
					running || scheduled
						? SquareIcon
						: download?.status === "error"
							? RotateCcwIcon
							: PlayIcon,
				disabled: showSpinner && !scheduled,
				onselect: runAction,
			});
		}
		items.push({
			label: m.home_open_instance(),
			icon: ArrowUpRightIcon,
			onselect: () => void goto(href),
		});
		return items;
	});
</script>

<InstanceMenu
	{instance}
	leadingItems={contextLeadingItems}
	triggerClass="btn btn-xs btn-square border-base-content/10 bg-base-100/60 hover:bg-base-100 backdrop-blur-xs"
>
	{#snippet target(menuProps, menuButton)}
		<article
			{...menuProps}
			data-panel
			class="rounded-box border-base-300 bg-base-200 hover:border-primary/60 has-[a[data-card-link]:focus-visible]:outline-primary group relative isolate flex min-h-44 cursor-pointer flex-col overflow-hidden border transition-[border-color] duration-150 has-[a[data-card-link]:focus-visible]:outline-2 has-[a[data-card-link]:focus-visible]:outline-offset-2"
		>
			{#if banner && failedSrc !== banner}
				<img
					src={banner}
					alt=""
					draggable="false"
					decoding="async"
					use:watchImage
					onload={() => (loadedSrc = banner)}
					onerror={() => (failedSrc = banner)}
					class={[
						"pointer-events-none absolute inset-0 -z-10 size-full object-cover transition-transform duration-500 select-none group-hover:scale-[1.04]",
						loadedSrc !== banner && "opacity-0",
						!playable && "opacity-50",
					]}
				/>
			{:else}
				<div
					class="pointer-events-none absolute inset-0 -z-10 flex items-start justify-end p-5 opacity-25"
					style="background-color: {color};"
				>
					<PaladinsIcon size={56} color={contrast} />
				</div>
			{/if}

			<div
				class="from-base-200 via-base-200/75 to-base-200/15 pointer-events-none absolute inset-0 -z-10 bg-linear-to-r from-15% via-55%"
			></div>
			<div
				class="from-base-200/95 via-base-200/35 pointer-events-none absolute inset-0 -z-10 bg-linear-to-t from-10% via-45% to-transparent"
			></div>

			<div class="flex items-start justify-between gap-2 px-4 pt-3.5">
				<div class="pointer-events-none flex min-w-0 flex-wrap items-center gap-1.5">
					{#if instance.version}
						<span
							class="rounded-field px-1.5 py-0.5 text-[11px] leading-4 font-bold tabular-nums shadow-xs"
							style="background-color: {color}; color: {contrast};"
						>
							{instance.version}
						</span>
					{/if}
					{#if badge}
						<span
							class="badge badge-sm shrink-0 whitespace-nowrap tabular-nums {badge.tone}"
						>
							{badge.label}
						</span>
					{/if}
					{#if server}
						<span
							class="bg-base-100/75 text-base-content rounded-field flex items-center gap-1 px-1.5 py-0.5 text-[11px] leading-4 font-semibold backdrop-blur-xs"
						>
							{#if server.rift?.iconUrl}
								<img
									src={server.rift.iconUrl}
									alt=""
									class="size-3 rounded-xs object-cover"
								/>
							{:else}
								<Icon icon={ServerIcon} size={11} class="text-primary" />
							{/if}
							<span>{server.name}</span>
						</span>
					{/if}
				</div>

				<div
					data-controller-skip
					class="relative z-20 shrink-0 opacity-0 transition-opacity group-focus-within:opacity-100 group-hover:opacity-100 has-[[data-state=open]]:opacity-100 [@media(hover:none)]:opacity-100"
				>
					{@render menuButton()}
				</div>
			</div>

			<div class="mt-auto flex items-end justify-between gap-3 px-4 pt-6 pb-4">
				<div class="min-w-0 flex-1">
					<a
						data-card-link
						{href}
						class="text-base-content block truncate text-lg leading-tight font-bold tracking-tight outline-none group-hover:underline after:absolute after:inset-0 after:z-10"
					>
						{instance.label}
					</a>

					<p class="text-base-content/70 mt-0.5 truncate text-xs">{summary}</p>

					<div
						class="text-base-content/65 mt-2 flex flex-wrap items-center gap-x-3 gap-y-0.5 text-xs"
					>
						{#if playable}
							<span class="flex items-center gap-1">
								<Icon icon={CpuIcon} size={12} />
								{instance.launchOptions.platform ?? "Win64"}
							</span>
							{#if mods}
								<span
									class="flex items-center gap-1 tabular-nums"
									title={m.library_mods_enabled({
										enabled: enabledMods,
										count: mods.length,
									})}
								>
									<Icon icon={PackageIcon} size={12} />
									{m.library_mods({ count: mods.length })}
								</span>
							{/if}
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

				<div data-controller-skip class="relative z-20 flex shrink-0 items-center gap-1.5">
					{#if running && playable}
						<InstanceSessionControls {instance} {busy} variant="card" />
					{/if}
					<button
						type="button"
						data-controller-play
						class={[
							"btn btn-sm min-w-22",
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
						aria-label={actionAriaLabel}
						title={migrating
							? m.launch_blocked_migrating()
							: scheduled
								? m.common_cancel_scheduled_launch()
								: actionAriaLabel}
						onclick={handleAction}
					>
						{#if showSpinner && !scheduled}
							<span class="loading loading-spinner loading-xs"></span>
						{:else if running || scheduled}
							<Icon icon={SquareIcon} size={14} />
						{:else if download?.status === "error"}
							<Icon icon={RotateCcwIcon} size={14} />
						{:else}
							<Icon icon={PlayIcon} size={14} />
						{/if}
						<span class="max-w-28 truncate tabular-nums">{playLabel}</span>
					</button>
				</div>
			</div>

			{#if phase === "downloading"}
				<div class="bg-base-300/70 pointer-events-none absolute inset-x-0 bottom-0 h-[3px]">
					<div
						class="bg-primary h-full transition-all duration-300"
						style:width={`${Math.max(4, percent)}%`}
					></div>
				</div>
			{/if}
		</article>
	{/snippet}
</InstanceMenu>
