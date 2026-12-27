<script lang="ts">
	import "$lib/styles/global.css";
	// @ts-ignore
	import "@fontsource-variable/ubuntu-sans-mono";
	import { goto } from "$app/navigation";
	import { page } from "$app/state";
	import { QueryClient, QueryClientProvider } from "@tanstack/svelte-query";
	import { Tooltip } from "bits-ui";
	import { untrack } from "svelte";
	import favicon from "$lib/assets/favicon.ico?url";
	import EpicAccountDialog from "$lib/components/epic/EpicAccountDialog.svelte";
	import AppShell from "$lib/components/layout/AppShell.svelte";
	import SigningKeyModal from "$lib/components/mods/SigningKeyModal.svelte";
	import OnboardingPage from "$lib/components/onboarding/OnboardingPage.svelte";
	import RiftAccountDialog from "$lib/components/rift/RiftAccountDialog.svelte";
	import { restoreRunningGames } from "$lib/core/launch";
	import { checkForCoreUpdatesAndInstall } from "$lib/core/mods";
	import { browseFilter } from "$lib/mods/browse.svelte";
	import { startInstallQueue } from "$lib/mods/installQueue.svelte";
	import { checkModUpdates } from "$lib/mods/updates.svelte";
	import { invoke } from "$lib/platform/api";
	import { setQueryClient } from "$lib/queries/client";
	import { prefetchRepoDiscover } from "$lib/queries/repo";
	import { restoreQueue } from "$lib/rigby/restore-queue";
	import { epicLogin } from "$lib/stores/epic.svelte";
	import { instanceMap } from "$lib/stores/instance.svelte";
	import { refreshStaleLoginServers } from "$lib/stores/login-servers.svelte";
	import { riftLogin } from "$lib/stores/rift.svelte";
	import { snapshotPaused } from "$lib/stores/snapshot.svelte";
	import { updaterStore } from "$lib/stores/updater.svelte";
	import type { Instance } from "$lib/types/instance";

	const { children } = $props();
	const queryClient = new QueryClient({
		defaultOptions: {
			queries: {
				gcTime: 15 * 60_000,
			},
		},
	});
	setQueryClient(queryClient);

	// Periodically dump localStorage to settings.json in the profile dir as a
	// recoverable snapshot (used by the migration path when switching storage
	// backends). The file itself is written host-side.
	$effect(() => {
		let lastSnapshot = "";
		const snapshot = async () => {
			if (snapshotPaused.value) return;
			try {
				const dump: Record<string, string> = {};
				for (let i = 0; i < localStorage.length; i++) {
					const k = localStorage.key(i);
					if (k) dump[k] = localStorage.getItem(k) ?? "";
				}
				const text = JSON.stringify(dump, null, 2);
				if (text === lastSnapshot) return;
				lastSnapshot = text;
				await invoke("settings:write-snapshot", { json: text });
			} catch (error) {
				console.warn("[settings] snapshot skipped:", error);
			}
		};
		void snapshot();
		const timer = setInterval(snapshot, 30_000);
		return () => clearInterval(timer);
	});

	let checkedLibrary = false;

	// Vite full reloads (and renderer crashes) drop the tracked games and the
	// restore queue while the host keeps their children running: pick them back
	// up from the host instead of starting over.
	let restored = false;
	let gamesRestored: Promise<unknown> = Promise.resolve();
	$effect(() => {
		if (restored) return;
		restored = true;
		// Queued mod installs wait for their game to close, so they start once the running
		// games are known.
		gamesRestored = restoreRunningGames().finally(startInstallQueue);
		void restoreQueue.adoptRunning();
	});

	const inOnboarding = $derived(page.url.pathname === "/onboarding");

	$effect(() => {
		if (!inOnboarding) prefetchRepoDiscover(browseFilter.sort);
	});

	$effect(() => {
		untrack(() => updaterStore.checkForUpdates(true));
	});

	// Refresh stale login server configs (older than 24h) on startup and check hourly.
	$effect(() => {
		void untrack(() => refreshStaleLoginServers());
		const timer = setInterval(() => void refreshStaleLoginServers(), 60 * 60 * 1000);
		return () => clearInterval(timer);
	});

	// Mod updates need to know which games run, so they wait for those to be restored.
	let modUpdatesReady = false;
	const checkMods = () => {
		if (modUpdatesReady && !inOnboarding) void checkModUpdates();
	};

	let coreUpdateChecked = false;
	$effect(() => {
		if (coreUpdateChecked) return;
		const instances = Object.values(instanceMap.value).filter(Boolean) as Instance[];
		if (instances.length === 0 && Object.keys(instanceMap.value).length === 0) return;
		coreUpdateChecked = true;
		void Promise.allSettled([gamesRestored, checkForCoreUpdatesAndInstall(instances)]).then(
			() => {
				modUpdatesReady = true;
				checkMods();
			},
		);
	});

	// People leave updates waiting, so every return to the launcher looks again; the mod
	// popup itself only asks again after its cooldown.
	let away = false;
	function returned() {
		if (!away) return;
		away = false;
		void updaterStore.checkForUpdates(true);
		checkMods();
	}

	// Once per launch: route through onboarding when no game instances exist yet.
	$effect(() => {
		if (checkedLibrary) return;
		checkedLibrary = true;
		if (Object.keys(instanceMap.value).length === 0) void goto("/onboarding");
	});
</script>

<svelte:window onblur={() => (away = true)} onfocus={returned} />

<svelte:head>
	<link rel="icon" href={favicon} />
	<title>Tempest Launcher</title>
</svelte:head>

<QueryClientProvider client={queryClient}>
	<Tooltip.Provider delayDuration={400}>
		{#if inOnboarding}
			<!-- Full-screen first-run experience; finishing navigates back to "/". -->
			<OnboardingPage />
		{:else}
			<AppShell {children} />
		{/if}
	</Tooltip.Provider>

	<!-- Global singleton: Settings, an instance's settings and a launch that needs an account. -->
	<EpicAccountDialog bind:open={epicLogin.open} note={epicLogin.note} />
	<RiftAccountDialog bind:open={riftLogin.open} server={riftLogin.server} note={riftLogin.note} />
</QueryClientProvider>

<!-- Global singleton: any surface can ask for a signing key name. -->
<SigningKeyModal />
