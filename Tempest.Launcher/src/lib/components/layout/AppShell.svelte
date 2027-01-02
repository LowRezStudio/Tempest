<script lang="ts">
	import { page } from "$app/state";
	import { TriangleAlertIcon } from "@hugeicons/core-free-icons";
	import { fade } from "svelte/transition";
	import ModUpdatesPrompt from "$lib/components/mods/ModUpdatesPrompt.svelte";
	import Sidebar from "$lib/components/sidebar/Sidebar.svelte";
	import ErrorDetails from "$lib/components/ui/ErrorDetails.svelte";
	import Icon from "$lib/components/ui/Icon.svelte";
	import LayoutDialogs from "$lib/components/ui/LayoutDialogs.svelte";
	import ToastStack from "$lib/components/ui/ToastStack.svelte";
	import { initGamepadNavigation } from "$lib/input/gamepad.svelte";
	import "$lib/platform/init.svelte";
	import "$lib/stores/flags.svelte";
	import "$lib/mods/deeplink.svelte";
	import "$lib/platform/tray.svelte";
	import "$lib/theme/theme.svelte";
	import { showInstanceSelect, handleInstanceSelected } from "$lib/mods/drop.svelte";
	import { m } from "$lib/paraglide/messages";
	import { invoke, listen, platform } from "$lib/platform/api";
	import { localeState } from "$lib/stores/locale.svelte";
	import { classicSidebar } from "$lib/stores/settings.svelte";
	import { currentWeather, onKonamiKey } from "$lib/theme/weather.svelte";
	import ControllerHints from "./ControllerHints.svelte";
	import HalloweenWebs from "./HalloweenWebs.svelte";
	import SeasonalDecorations from "./SeasonalDecorations.svelte";
	import SeasonalWeather from "./SeasonalWeather.svelte";
	import TopBar from "./TopBar.svelte";
	import WindowControls from "./WindowControls.svelte";

	const { children } = $props();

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

	function handleStripDblClick(event: MouseEvent) {
		if (!customTitlebar) return;
		if (
			event.target instanceof Element &&
			event.target.closest("button, a, input, select, textarea, [role='button']")
		) {
			return;
		}
		void invoke("window:toggle-maximize");
	}

	$effect(() => initGamepadNavigation());

	let localShowInstanceSelect = $state(false);
	$effect(() => {
		localShowInstanceSelect = showInstanceSelect.value;
	});
	$effect(() => {
		showInstanceSelect.value = localShowInstanceSelect;
	});
</script>

<svelte:window onkeydown={onKonamiKey} />

{#snippet mainContent()}
	{#if currentWeather.value?.kind}
		{@const kind = currentWeather.value.kind}
		{#key kind}
			<div class="absolute inset-0" transition:fade={{ duration: 600 }}>
				<SeasonalWeather {kind} />
			</div>
		{/key}
	{/if}
	{#if currentWeather.value?.spooky}
		<div class="absolute inset-0" transition:fade={{ duration: 600 }}>
			<HalloweenWebs />
		</div>
	{/if}
	<svelte:boundary>
		{#key page.url.pathname}
			<div class="page-transition">
				{@render children?.()}
			</div>
		{/key}

		{#snippet failed(error)}
			<div class="flex h-full flex-col items-center justify-center gap-4 p-6 text-center">
				<div role="alert" class="alert alert-error max-w-md">
					<Icon icon={TriangleAlertIcon} />
					<div>
						<p class="font-semibold">{m.error_section_title()}</p>
						<p class="text-sm opacity-80">{m.error_section_description()}</p>
					</div>
					<button class="btn btn-outline btn-sm" onclick={() => location.reload()}>
						{m.error_reload()}
					</button>
				</div>
				<ErrorDetails {error} class="w-full max-w-md" />
			</div>
		{/snippet}
	</svelte:boundary>
	<SeasonalDecorations />
{/snippet}

{#key localeState.current}
	{#if classicSidebar.value}
		<div class="bg-base-300 flex h-screen w-full overflow-hidden">
			<Sidebar macTrafficLightInset={customTitlebar && isMac && !fullscreen} />
			<div class="flex min-w-0 flex-1 flex-col overflow-hidden">
				{#if customTitlebar && (isWin || isLinux)}
					<!-- svelte-ignore a11y_no_static_element_interactions -->
					<div
						class={[
							"titlebar-drag bg-base-300 flex h-8 min-h-8 shrink-0 items-center justify-end select-none",
							isLinux && "px-2",
						]}
						ondblclick={handleStripDblClick}
					>
						<WindowControls {maximized} />
					</div>
				{/if}
				<!-- Pages leave their background to main, so the weather and the Halloween webs fall behind
				     their cards -->
				<main class="bg-base-100 relative min-h-0 flex-1 overflow-hidden">
					{@render mainContent()}
				</main>
				<ControllerHints />
			</div>
		</div>
	{:else}
		<div class="bg-base-300 flex h-screen w-full flex-col overflow-hidden">
			<TopBar />
			<!-- Pages leave their background to main, so the weather and the Halloween webs fall behind
			     their cards -->
			<main
				class="bg-base-100 border-base-300/60 rounded-box relative mx-2 mb-2 min-h-0 flex-1 overflow-hidden border"
			>
				{@render mainContent()}
			</main>
			<ControllerHints />
		</div>
	{/if}
{/key}
<!-- Dialogs live outside the locale key so an in-progress wizard keeps its
	state when the user commits a language change. -->
<LayoutDialogs
	bind:showInstanceSelect={localShowInstanceSelect}
	onselect={handleInstanceSelected}
	oncancel={() => {}}
/>
<ModUpdatesPrompt />
<ToastStack />

<style>
	.page-transition {
		position: absolute;
		inset: 0;
		overflow-y: auto;
		animation: page-enter 180ms var(--ease-snappy) both;
	}

	:global(.page-transition:has(~ .page-transition)) {
		animation: page-exit 180ms var(--ease-smooth) both;
	}
</style>
