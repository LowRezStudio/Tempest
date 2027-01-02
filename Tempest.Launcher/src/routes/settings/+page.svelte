<script lang="ts">
	import { afterNavigate } from "$app/navigation";
	import { page } from "$app/state";
	import {
		AppWindowIcon,
		CircleArrowUpIcon,
		CpuIcon,
		DrinkIcon,
		FlagIcon,
		FolderOpenIcon,
		FolderSearchIcon,
		GameController02Icon,
		GlobeIcon,
		InfoIcon,
		PaletteIcon,
		RefreshCwIcon,
		RocketIcon,
		ServerIcon,
		SidebarLeftIcon,
		SlidersHorizontalIcon,
		SnowflakeIcon,
		TerminalIcon,
		TrashIcon,
		TriangleAlertIcon,
		UserRoundIcon,
	} from "@hugeicons/core-free-icons";
	import { useQueryClient } from "@tanstack/svelte-query";
	import ActionRow from "$lib/components/ui/ActionRow.svelte";
	import Icon from "$lib/components/ui/Icon.svelte";
	import Modal from "$lib/components/ui/Modal.svelte";
	import Panel from "$lib/components/ui/Panel.svelte";
	import SectionNav from "$lib/components/ui/SectionNav.svelte";
	import { SectionTracker, type PageSection } from "$lib/components/ui/sections.svelte";
	import SwitchRow from "$lib/components/ui/SwitchRow.svelte";
	import { autoImportInstances, autoImportState } from "$lib/core/auto-import.svelte";
	import FeatureFlagsSettings from "$lib/dev/FeatureFlagsSettings.svelte";
	import { m } from "$lib/paraglide/messages";
	import { locales } from "$lib/paraglide/runtime";
	import { invoke, open, openUrl, platform } from "$lib/platform/api";
	import { createAboutInfoQuery, createClientIdQuery } from "$lib/queries/about";
	import CliInstall from "$lib/settings/CliInstall.svelte";
	import EpicAccounts from "$lib/settings/EpicAccounts.svelte";
	import FastStartupSettings from "$lib/settings/FastStartupSettings.svelte";
	import LoginServers from "$lib/settings/LoginServers.svelte";
	import ThemePicker from "$lib/settings/ThemePicker.svelte";
	import { createActivePrivateServerAccount } from "$lib/stores/account.svelte";
	import { lastLaunchedInstance } from "$lib/stores/instance.svelte";
	import { localeLabels, localeState } from "$lib/stores/locale.svelte";
	import { openRiftLogin } from "$lib/stores/rift.svelte";
	import {
		autoInstallModUpdates,
		classicSidebar,
		customThemeCSS,
		defaultInstancePath,
		modRepositoryURL,
		openSslCapFix,
		seasonalEffects,
		theme,
		username,
	} from "$lib/stores/settings.svelte";
	import { snapshotPaused } from "$lib/stores/snapshot.svelte";
	import { updaterStore } from "$lib/stores/updater.svelte";
	import { weatherOverride } from "$lib/theme/weather.svelte";
	import WineSettings from "$lib/wine/WineSettings.svelte";

	const queryClient = useQueryClient();
	const activeAccount = createActivePrivateServerAccount(
		() => lastLaunchedInstance.value?.launchOptions.loginServerId,
	);

	const DEFAULT_REPOSITORY = "https://mods.lowrezstudio.com";
	const isWindows = platform() === "windows";
	const buildType = import.meta.env.DEV ? "Development" : "Production";

	const sections: PageSection[] = $derived([
		{ id: "general", title: m.settings_general(), icon: SlidersHorizontalIcon },
		{ id: "login-servers", title: m.settings_login_servers_title(), icon: ServerIcon },
		{ id: "appearance", title: m.settings_appearance(), icon: PaletteIcon },
		{ id: "launching", title: m.settings_launching(), icon: RocketIcon },
		{ id: "epic-games", title: m.settings_epic_title(), icon: GameController02Icon },
		...(isWindows ? [] : [{ id: "wine", title: m.settings_wine(), icon: DrinkIcon }]),
		{ id: "mod-repository", title: m.settings_mod_repository(), icon: GlobeIcon },
		{ id: "terminal", title: m.settings_cli_title(), icon: TerminalIcon },
		...(import.meta.env.DEV
			? [{ id: "feature-flags", title: m.settings_feature_flags(), icon: FlagIcon }]
			: []),
		{
			id: "danger-zone",
			title: m.settings_danger_zone(),
			icon: TriangleAlertIcon,
			tone: "danger",
		},
	]);
	const tracker = new SectionTracker(() => sections);

	// /settings#epic-games (linked from an instance's sign-in) lands on that panel.
	afterNavigate(() => {
		const id = page.url.hash.slice(1);
		if (!id || !sections.some((section) => section.id === id)) return;
		// The panels exist once the page has rendered.
		requestAnimationFrame(() => tracker.jump(id));
	});

	async function browsePath() {
		const selected = await open({
			directory: true,
			multiple: false,
			title: m.settings_select_instance_folder(),
		});

		if (selected) {
			defaultInstancePath.value = selected;
		}
	}

	let customTitlebar = $state(
		typeof window !== "undefined" ? (window.__windowChrome?.customTitlebar ?? true) : true,
	);
	let titlebarRestartRequired = $state(false);

	$effect(() => {
		void invoke("window:get-state")
			.then((state) => {
				customTitlebar = state.customTitlebar;
			})
			.catch(() => {});
	});

	async function toggleCustomTitlebar(enabled: boolean) {
		customTitlebar = enabled;
		try {
			const res = await invoke("window:set-custom-titlebar", { enabled });
			customTitlebar = res.customTitlebar;
			titlebarRestartRequired = res.restartRequired;
		} catch (error) {
			console.error("Failed to save titlebar preference:", error);
		}
	}

	function scanForInstalls() {
		void autoImportInstances(queryClient, { includeDismissed: true });
	}

	let confirmClear = $state(false);
	function resetAll() {
		// Pause the layout's snapshot interval first: a tick firing between the
		// snapshot deletion and the clear() below would re-dump localStorage into
		// settings.json, and the startup migration would import everything back.
		snapshotPaused.value = true;
		// Also drop the settings.json snapshot, otherwise the startup migration
		// imports everything right back after the reload.
		void (async () => {
			try {
				await invoke("settings:delete-snapshot");
			} catch {
				/* nothing to remove */
			}
			localStorage.clear();
			location.href = "/";
		})();
	}

	const aboutQuery = createAboutInfoQuery();
	const clientIdQuery = createClientIdQuery();
	const about = $derived(aboutQuery.data);
	const builtOn = $derived(about ? new Date(about.buildDate).toLocaleDateString() : "...");
	const checkingUpdates = $derived(updaterStore.status === "checking");
</script>

<div
	class="@container h-full overflow-y-auto"
	onscroll={tracker.track}
	onscrollend={tracker.settle}
	onwheel={tracker.settle}
>
	<div
		class="mx-auto grid w-full max-w-6xl items-start gap-4 px-4 py-6 @3xl:grid-cols-[minmax(0,1fr)_18rem]"
	>
		<div class="flex min-w-0 flex-col gap-4">
			<Panel {...tracker.panel("general")}>
				<div class="mb-3">
					<ActionRow
						icon={UserRoundIcon}
						title={m.settings_account_title()}
						hint={activeAccount.displayName
							? `${activeAccount.displayName} · ${activeAccount.server?.name ?? "Rift"}`
							: m.rift_spotlight_description()}
					>
						{#if activeAccount.displayName}
							<button
								type="button"
								class="btn btn-sm shrink-0"
								onclick={() => tracker.jump("login-servers")}
							>
								{m.rift_manage_servers()}
							</button>
						{:else if activeAccount.riftServer}
							<button
								type="button"
								class="btn btn-primary btn-sm shrink-0"
								onclick={() => openRiftLogin(activeAccount.riftServer!)}
							>
								{m.rift_sign_in()}
							</button>
						{/if}
					</ActionRow>
				</div>
				<div class="grid items-start gap-3 @lg:grid-cols-2">
					<div class="flex flex-col gap-1">
						<label for="username-input" class="text-base-content/60 text-xs"
							>{m.settings_fallback_username()}</label
						>
						<input
							id="username-input"
							type="text"
							class="input input-sm w-full"
							bind:value={username.value}
							placeholder={m.settings_fallback_username_hint()}
						/>
					</div>
					<label class="flex flex-col gap-1">
						<span class="text-base-content/60 text-xs">{m.common_language()}</span>
						<select class="select select-sm w-full" bind:value={localeState.current}>
							{#each locales as loc (loc)}
								<option value={loc}
									>{localeLabels[loc]?.flag ?? ""}
									{localeLabels[loc]?.label ?? loc.toUpperCase()}</option
								>
							{/each}
						</select>
					</label>
					<div class="flex flex-col gap-1 @lg:col-span-2">
						<label for="instance-path-input" class="text-base-content/60 text-xs"
							>{m.settings_default_instance_path()}</label
						>
						<div class="join w-full">
							<input
								id="instance-path-input"
								type="text"
								class="input input-sm join-item min-w-0 flex-1 font-mono"
								spellcheck="false"
								bind:value={defaultInstancePath.value}
								placeholder={m.settings_select_directory()}
							/>
							<button type="button" class="btn btn-sm join-item" onclick={browsePath}>
								<Icon icon={FolderOpenIcon} size={14} />
								{m.common_browse()}
							</button>
						</div>
					</div>
				</div>
				<div class="mt-3 flex flex-col gap-3">
					<SwitchRow
						bind:checked={autoInstallModUpdates.value}
						icon={CircleArrowUpIcon}
						title={m.settings_auto_install_mod_updates()}
						hint={m.settings_auto_install_mod_updates_hint()}
					/>
					<ActionRow
						icon={FolderSearchIcon}
						title={m.settings_scan_installs()}
						hint={m.settings_scan_installs_hint()}
					>
						<button
							type="button"
							class="btn btn-sm shrink-0"
							disabled={autoImportState.scanning}
							onclick={scanForInstalls}
						>
							{#if autoImportState.scanning}
								<span class="loading loading-spinner loading-xs"></span>
							{:else}
								<Icon icon={RefreshCwIcon} size={14} />
							{/if}
							{m.settings_scan_now()}
						</button>
					</ActionRow>
				</div>
			</Panel>

			<Panel {...tracker.panel("login-servers")}>
				<LoginServers />
			</Panel>

			<Panel {...tracker.panel("appearance")}>
				<ThemePicker />
				{#if theme.value === "custom"}
					<label class="mt-3 flex flex-col gap-1">
						<span class="text-base-content/60 text-xs"
							>{m.settings_theme_custom_css()}</span
						>
						<textarea
							class="textarea textarea-sm w-full font-mono text-xs"
							rows="12"
							spellcheck="false"
							bind:value={customThemeCSS.value}
							placeholder="Paste a daisyUI @plugin &quot;daisyui/theme&quot; block..."
						></textarea>
					</label>
					<p class="text-base-content/60 mt-1 text-xs">
						<button
							type="button"
							class="link"
							onclick={() => openUrl("https://daisyui.com/theme-generator/")}
							>daisyui.com/theme-generator</button
						>
						{m.settings_theme_custom_themes_link()}
					</p>
				{/if}
				<div class="mt-3">
					<!-- Flipping it also ends a Konami code toggle, so what shows matches the switch -->
					<SwitchRow
						bind:checked={
							() => seasonalEffects.value,
							(on) => {
								seasonalEffects.value = on;
								weatherOverride.value = null;
							}
						}
						icon={SnowflakeIcon}
						title={m.settings_seasonal_effects()}
						hint={m.settings_seasonal_effects_hint()}
					/>
				</div>
				<div class="mt-3 flex flex-col gap-3">
					<SwitchRow
						bind:checked={classicSidebar.value}
						icon={SidebarLeftIcon}
						title={m.settings_classic_sidebar()}
						hint={m.settings_classic_sidebar_hint()}
					/>
					<SwitchRow
						bind:checked={() => customTitlebar, (on) => void toggleCustomTitlebar(on)}
						icon={AppWindowIcon}
						title={m.settings_custom_titlebar()}
						hint={m.settings_custom_titlebar_hint()}
					/>
					{#if titlebarRestartRequired}
						<div class="flex justify-end">
							<button
								type="button"
								class="btn btn-primary btn-xs"
								onclick={() => void invoke("app:relaunch")}
							>
								<Icon icon={RefreshCwIcon} size={12} />
								{m.settings_restart_to_apply()}
							</button>
						</div>
					{/if}
				</div>
			</Panel>

			<Panel {...tracker.panel("launching")}>
				<SwitchRow
					bind:checked={openSslCapFix.value}
					icon={CpuIcon}
					title={m.settings_open_ssl_fix()}
					hint={m.settings_open_ssl_fix_description()}
				/>
				<div class="mt-3">
					<FastStartupSettings />
				</div>
			</Panel>

			<Panel {...tracker.panel("epic-games")}>
				<EpicAccounts />
			</Panel>

			{#if !isWindows}
				<Panel {...tracker.panel("wine")}>
					<WineSettings />
				</Panel>
			{/if}

			<Panel {...tracker.panel("mod-repository")}>
				<div class="flex flex-col gap-1">
					<label for="repo-url-input" class="text-base-content/60 text-xs"
						>{m.settings_mod_repository_url()}</label
					>
					<div class="join w-full">
						<input
							id="repo-url-input"
							type="url"
							class="input input-sm join-item min-w-0 flex-1 font-mono"
							spellcheck="false"
							bind:value={modRepositoryURL.value}
							placeholder={DEFAULT_REPOSITORY}
						/>
						<button
							type="button"
							class="btn btn-sm join-item"
							disabled={modRepositoryURL.value === DEFAULT_REPOSITORY}
							onclick={() => (modRepositoryURL.value = DEFAULT_REPOSITORY)}
						>
							{m.common_reset()}
						</button>
					</div>
				</div>
			</Panel>

			<Panel {...tracker.panel("terminal")}>
				<CliInstall />
			</Panel>

			{#if import.meta.env.DEV}
				<Panel {...tracker.panel("feature-flags")}>
					<FeatureFlagsSettings />
				</Panel>
			{/if}

			<Panel {...tracker.panel("danger-zone")}>
				<p class="text-base-content/70 mb-3 text-sm">{m.settings_reset_warning()}</p>
				<button
					type="button"
					class="btn btn-error btn-soft btn-sm"
					onclick={() => (confirmClear = true)}
				>
					<Icon icon={TrashIcon} size={14} />
					{m.settings_clear_all()}…
				</button>
			</Panel>
		</div>

		<aside class="flex flex-col gap-3 @3xl:sticky @3xl:top-6">
			<div
				data-panel
				class="bg-base-200 border-base-300 rounded-box border p-4 @max-3xl:hidden"
			>
				<SectionNav {tracker} />
			</div>

			<div
				data-panel
				class="bg-base-200 border-base-300 rounded-box flex flex-col gap-3 border p-4"
			>
				<div class="flex items-center gap-2">
					<span
						class="bg-base-300 flex size-5 shrink-0 items-center justify-center rounded-full"
						><Icon icon={InfoIcon} size={12} /></span
					>
					<h2 class="text-sm font-semibold">{m.settings_about()}</h2>
				</div>
				<dl class="grid grid-cols-2 gap-3 text-sm">
					<div class="min-w-0">
						<dt class="text-base-content/60 text-xs">{m.settings_version()}</dt>
						<dd class="truncate font-mono">{about?.appVersion ?? "..."}</dd>
					</div>
					<div class="min-w-0">
						<dt class="text-base-content/60 text-xs">{m.settings_environment()}</dt>
						<dd class="truncate">{buildType}</dd>
					</div>
					<div class="min-w-0">
						<dt class="text-base-content/60 text-xs">{m.settings_build_date()}</dt>
						<dd class="truncate" title={about?.buildDate}>{builtOn}</dd>
					</div>
					<div class="min-w-0">
						<dt class="text-base-content/60 text-xs">{m.settings_os_arch()}</dt>
						<dd class="truncate font-mono">
							{about ? `${about.architecture}-${about.osName}` : "..."}
						</dd>
					</div>
					<div class="col-span-2 min-w-0">
						<dt class="text-base-content/60 text-xs">{m.settings_client_id()}</dt>
						<dd class="mt-1 space-y-1">
							{#if clientIdQuery.error}
								<p class="text-error text-xs" role="alert">
									{m.settings_client_id_failed({
										error: clientIdQuery.error.message,
									})}
								</p>
								<button
									type="button"
									class="btn btn-ghost btn-xs"
									disabled={clientIdQuery.isFetching}
									onclick={() => void clientIdQuery.refetch()}
									>{m.common_retry()}</button
								>
							{:else}
								<code class="font-mono text-xs break-all select-all"
									>{clientIdQuery.data ?? m.common_loading()}</code
								>
							{/if}
						</dd>
					</div>
				</dl>
				<button
					type="button"
					class="btn btn-sm w-full"
					disabled={checkingUpdates}
					onclick={() => updaterStore.checkForUpdates(false)}
				>
					{#if checkingUpdates}
						<span class="loading loading-spinner loading-xs"></span>
					{:else}
						<Icon icon={RefreshCwIcon} size={14} />
					{/if}
					{m.settings_check_for_updates()}
				</button>
			</div>
		</aside>
	</div>
</div>

<Modal
	bind:open={confirmClear}
	title={m.settings_clear_all_title()}
	class="max-w-sm"
	onsubmit={resetAll}
>
	<p class="text-base-content/70 text-sm">{m.settings_clear_all_confirm_text()}</p>
	{#snippet actions()}
		<button type="button" class="btn btn-ghost btn-sm" onclick={() => (confirmClear = false)}>
			{m.common_cancel()}
		</button>
		<button type="submit" class="btn btn-error btn-sm">
			<Icon icon={TrashIcon} size={14} />
			{m.settings_clear_all()}
		</button>
	{/snippet}
</Modal>
