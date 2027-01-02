<script lang="ts">
	import { page } from "$app/state";
	import {
		ArrowLeftIcon,
		DownloadIcon,
		LayoutGridIcon,
		NewspaperIcon,
		PackageIcon,
		ScrollTextIcon,
		SettingsIcon,
	} from "@hugeicons/core-free-icons";
	import tempestLogo from "$lib/assets/tempest-logo.png";
	import Icon from "$lib/components/ui/Icon.svelte";
	import { browseFilter } from "$lib/mods/browse.svelte";
	import { modDownloadItems } from "$lib/mods/modDownloads.svelte";
	import { m } from "$lib/paraglide/messages";
	import { invoke, listen, platform } from "$lib/platform/api";
	import { createBlogFeedQuery } from "$lib/queries/feed";
	import { createReleasesQuery } from "$lib/queries/release";
	import { prefetchRepoDiscover } from "$lib/queries/repo";
	import { queueItems } from "$lib/rigby/stores.svelte";
	import { goBack } from "$lib/stores/navigation";
	import { lastSeenNewsLink, lastSeenReleaseVersion } from "$lib/stores/news.svelte";
	import { processesList } from "$lib/stores/processes.svelte";
	import { updaterStore } from "$lib/stores/updater.svelte";
	import RiftAccountMenu from "./RiftAccountMenu.svelte";

	const os = platform();
	const isMac = os === "macos";
	const isWin = os === "windows";
	const isLinux = os === "linux";

	let customTitlebar = $state(
		typeof window !== "undefined" ? (window.__windowChrome?.customTitlebar ?? true) : true,
	);
	let maximized = $state(false);
	let fullscreen = $state(false);

	$effect(() => {
		let active = true;
		void invoke("window:get-state")
			.then((state) => {
				if (!active) return;
				customTitlebar = state.customTitlebar;
				maximized = state.maximized;
				fullscreen = state.fullscreen;
			})
			.catch(() => {});

		let unlisten: (() => void) | undefined;
		void listen("window:state-changed", (payload) => {
			maximized = payload.maximized;
			fullscreen = payload.fullscreen;
		}).then((fn) => {
			if (active) unlisten = fn;
			else fn();
		});

		return () => {
			active = false;
			unlisten?.();
		};
	});

	const pathname = $derived(page.url.pathname);
	const onInstances = $derived(
		pathname === "/" || pathname.startsWith("/instance/") || pathname === "/library",
	);
	const onBrowse = $derived(pathname === "/browse" || pathname.startsWith("/browse/"));
	const isSubpage = $derived(pathname !== "/" && pathname !== "/browse");
	const backFallback = $derived(pathname.startsWith("/browse/") ? "/browse" : "/");
	const onNews = $derived(pathname === "/news");
	const onLogs = $derived(pathname === "/logs");
	const onSettings = $derived(pathname === "/settings");
	const onDownloads = $derived(pathname === "/downloads");

	const feedQuery = createBlogFeedQuery();
	const releasesQuery = createReleasesQuery();
	const hasUnreadNews = $derived(
		(!!feedQuery.data?.[0]?.link && feedQuery.data[0].link !== lastSeenNewsLink.value) ||
			(!!releasesQuery.data?.[0]?.version &&
				releasesQuery.data[0].version !== lastSeenReleaseVersion.value),
	);

	const hasRunningGame = $derived(processesList.value.length > 0);
	const allDownloads = $derived([...queueItems.value, ...modDownloadItems.value]);
	const hasDownloads = $derived(allDownloads.length > 0);
	const activeDownloads = $derived(
		allDownloads.filter((i) => i.status === "running" || i.status === "pending"),
	);
	const failedDownloads = $derived(allDownloads.filter((i) => i.status === "error"));
	const updateAvailable = $derived(updaterStore.status === "available");

	function handleBarDblClick(event: MouseEvent) {
		if (!customTitlebar) return;
		if (
			event.target instanceof Element &&
			event.target.closest("button, a, input, select, textarea, [role='button']")
		) {
			return;
		}
		void invoke("window:toggle-maximize");
	}
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<header
	data-topbar
	class={[
		"navbar bg-base-300 h-12 min-h-12 shrink-0 gap-2 px-3 py-0 select-none",
		customTitlebar && "titlebar-drag",
		customTitlebar && isMac && !fullscreen && "pl-20",
		customTitlebar && isWin && "pr-0",
	]}
	ondblclick={handleBarDblClick}
>
	<div class="navbar-start gap-1.5">
		{#if isSubpage}
			<button
				type="button"
				class="btn btn-ghost btn-sm btn-square titlebar-no-drag size-8"
				aria-label={m.nav_back()}
				title={m.nav_back()}
				onclick={() => goBack(backFallback)}
			>
				<Icon icon={ArrowLeftIcon} size={16} />
			</button>
		{:else}
			<span class="flex items-center gap-2 pr-1">
				<img src={tempestLogo} alt="" class="size-5 shrink-0" draggable="false" />
				<span class="hidden text-sm font-semibold tracking-tight sm:inline">Tempest</span>
			</span>
		{/if}
	</div>

	<nav class="navbar-center titlebar-no-drag flex items-center gap-1" aria-label="Main">
		<a
			href="/"
			class={[
				"btn btn-ghost btn-sm h-8 gap-1.5 px-3 font-medium",
				onInstances && "bg-base-content/10 text-primary",
			]}
			aria-current={onInstances ? "page" : undefined}
		>
			<Icon icon={LayoutGridIcon} size={15} />
			<span>{m.nav_instances()}</span>
		</a>
		<a
			href="/browse"
			class={[
				"btn btn-ghost btn-sm h-8 gap-1.5 px-3 font-medium",
				onBrowse && "bg-base-content/10 text-primary",
			]}
			aria-current={onBrowse ? "page" : undefined}
			onpointerenter={() => prefetchRepoDiscover(browseFilter.sort)}
			onfocus={() => prefetchRepoDiscover(browseFilter.sort)}
		>
			<Icon icon={PackageIcon} size={15} />
			<span>{m.nav_browse()}</span>
		</a>
	</nav>

	<div class="navbar-end h-full gap-1">
		<RiftAccountMenu />

		{#if hasDownloads}
			<a
				href="/downloads"
				class={[
					"btn btn-ghost btn-sm btn-square indicator titlebar-no-drag size-8",
					onDownloads && "bg-base-content/10 text-primary",
				]}
				aria-label={m.sidebar_downloads()}
				title={m.sidebar_downloads()}
			>
				{#if failedDownloads.length > 0}
					<span class="indicator-item status status-error status-xs top-1.5 right-1.5"
					></span>
				{:else if activeDownloads.length > 0}
					<span
						class="indicator-item status status-primary status-xs top-1.5 right-1.5 animate-pulse"
					></span>
				{/if}
				<Icon icon={DownloadIcon} size={16} />
			</a>
		{/if}

		<a
			href="/logs"
			class={[
				"btn btn-ghost btn-sm btn-square indicator titlebar-no-drag size-8",
				onLogs && "bg-base-content/10 text-primary",
			]}
			aria-label={m.sidebar_logs()}
			title={m.sidebar_logs()}
		>
			{#if hasRunningGame}
				<span class="indicator-item status status-success status-xs top-1.5 right-1.5"
				></span>
			{/if}
			<Icon icon={ScrollTextIcon} size={16} />
		</a>

		<a
			href="/news"
			class={[
				"btn btn-ghost btn-sm btn-square indicator titlebar-no-drag size-8",
				onNews && "bg-base-content/10 text-primary",
			]}
			aria-label={m.nav_news()}
			title={m.nav_news()}
		>
			{#if hasUnreadNews}
				<span class="indicator-item status status-accent status-xs top-1.5 right-1.5"
				></span>
			{/if}
			<Icon icon={NewspaperIcon} size={16} />
		</a>

		<a
			href="/settings"
			class={[
				"btn btn-ghost btn-sm btn-square indicator titlebar-no-drag size-8",
				onSettings && "bg-base-content/10 text-primary",
			]}
			aria-label={m.sidebar_settings()}
			title={m.sidebar_settings()}
		>
			{#if updateAvailable}
				<span class="indicator-item status status-primary status-xs top-1.5 right-1.5"
				></span>
			{/if}
			<Icon icon={SettingsIcon} size={16} />
		</a>

		{#if customTitlebar && isWin}
			<div class="titlebar-no-drag ml-2 flex h-full shrink-0 items-stretch">
				<button
					type="button"
					class="hover:bg-base-content/10 active:bg-base-content/15 flex h-full w-11 items-center justify-center transition-colors"
					aria-label={m.window_minimize()}
					onclick={() => void invoke("window:minimize")}
				>
					<svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
						<path d="M0 5h10" stroke="currentColor" stroke-width="1" />
					</svg>
				</button>
				<button
					type="button"
					class="hover:bg-base-content/10 active:bg-base-content/15 flex h-full w-11 items-center justify-center transition-colors"
					aria-label={maximized ? m.window_restore() : m.window_maximize()}
					onclick={() => void invoke("window:toggle-maximize")}
				>
					{#if maximized}
						<svg
							width="10"
							height="10"
							viewBox="0 0 10 10"
							fill="none"
							aria-hidden="true"
						>
							<path
								d="M2.5 2.5v-1.5h6.5v6.5h-1.5"
								stroke="currentColor"
								stroke-width="1"
							/>
							<rect
								x="1"
								y="2.5"
								width="6.5"
								height="6.5"
								stroke="currentColor"
								stroke-width="1"
							/>
						</svg>
					{:else}
						<svg
							width="10"
							height="10"
							viewBox="0 0 10 10"
							fill="none"
							aria-hidden="true"
						>
							<rect
								x="1"
								y="1"
								width="8"
								height="8"
								stroke="currentColor"
								stroke-width="1"
							/>
						</svg>
					{/if}
				</button>
				<button
					type="button"
					class="flex h-full w-11 items-center justify-center transition-colors hover:bg-[#e81123] hover:text-white active:bg-[#c50f1f]"
					aria-label={m.window_close()}
					onclick={() => void invoke("window:close")}
				>
					<svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
						<path d="M1 1l8 8M9 1l-8 8" stroke="currentColor" stroke-width="1" />
					</svg>
				</button>
			</div>
		{:else if customTitlebar && isLinux}
			<div class="titlebar-no-drag ml-1 flex shrink-0 items-center gap-1">
				<button
					type="button"
					class="btn btn-ghost btn-xs btn-circle size-7"
					aria-label={m.window_minimize()}
					onclick={() => void invoke("window:minimize")}
				>
					<svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
						<path
							d="M1.5 6.5h7"
							stroke="currentColor"
							stroke-width="1.4"
							stroke-linecap="round"
						/>
					</svg>
				</button>
				<button
					type="button"
					class="btn btn-ghost btn-xs btn-circle size-7"
					aria-label={maximized ? m.window_restore() : m.window_maximize()}
					onclick={() => void invoke("window:toggle-maximize")}
				>
					{#if maximized}
						<svg
							width="10"
							height="10"
							viewBox="0 0 10 10"
							fill="none"
							aria-hidden="true"
						>
							<path
								d="M3 3V1.5h5.5V7H7"
								stroke="currentColor"
								stroke-width="1.2"
								stroke-linejoin="round"
							/>
							<rect
								x="1.5"
								y="3"
								width="5.5"
								height="5.5"
								rx="0.5"
								stroke="currentColor"
								stroke-width="1.2"
							/>
						</svg>
					{:else}
						<svg
							width="10"
							height="10"
							viewBox="0 0 10 10"
							fill="none"
							aria-hidden="true"
						>
							<rect
								x="1.75"
								y="1.75"
								width="6.5"
								height="6.5"
								rx="0.75"
								stroke="currentColor"
								stroke-width="1.3"
							/>
						</svg>
					{/if}
				</button>
				<button
					type="button"
					class="btn btn-ghost btn-xs btn-circle hover:bg-error/20 hover:text-error size-7"
					aria-label={m.window_close()}
					onclick={() => void invoke("window:close")}
				>
					<svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
						<path
							d="M2 2l6 6M8 2l-6 6"
							stroke="currentColor"
							stroke-width="1.4"
							stroke-linecap="round"
						/>
					</svg>
				</button>
			</div>
		{/if}
	</div>
</header>
