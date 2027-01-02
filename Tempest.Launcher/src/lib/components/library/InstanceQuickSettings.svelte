<script lang="ts">
	import { goto } from "$app/navigation";
	import { CpuIcon, ServerIcon, TerminalIcon } from "@hugeicons/core-free-icons";
	import AuthLogo from "$lib/components/ui/AuthLogo.svelte";
	import Icon from "$lib/components/ui/Icon.svelte";
	import { authProviderOf, updateLaunchOptions } from "$lib/core/launch-options";
	import { activePreset } from "$lib/core/presets";
	import { m } from "$lib/paraglide/messages";
	import { createEpicAccountsQuery } from "$lib/queries/epic";
	import { createInstancePlatformsQuery } from "$lib/queries/instance";
	import { openEpicLogin } from "$lib/stores/epic.svelte";
	import { loginServers } from "$lib/stores/login-servers.svelte";
	import { instancePlatforms, type Instance, type InstancePlatform } from "$lib/types/instance";
	import { parseArgs } from "$lib/utils/args";
	import { gameFolderOf } from "$lib/utils/gameFolder";
	import InstanceFolderMenu from "./InstanceFolderMenu.svelte";
	import QuickSettingMenu, {
		chipClass,
		type QuickSettingOption,
	} from "./QuickSettingMenu.svelte";

	let {
		instance,
		isRunning,
		showPlatformAndArgs = true,
	}: {
		instance: Instance;
		isRunning: boolean;
		showPlatformAndArgs?: boolean;
	} = $props();

	const OFFICIAL = "hirez";

	// ---- Login server ----

	const server = $derived(
		loginServers.value.find((s) => s.id === instance.launchOptions.loginServerId),
	);
	const serverOptions: QuickSettingOption[] = $derived([
		...loginServers.value.map((s) => ({
			value: s.id,
			title: s.name,
			hint: s.rift?.description || s.baseUrl,
		})),
		{
			value: OFFICIAL,
			title: m.instance_login_server_hirez(),
			hint: m.instance_login_server_hirez_desc(),
		},
	]);

	// ---- Sign-in: a provider, or `epic:<account>` for one Epic account of several ----

	const accountsQuery = createEpicAccountsQuery();
	const accounts = $derived(accountsQuery.data?.accounts ?? []);
	const defaultAccount = $derived(
		accounts.find((a) => a.accountId === accountsQuery.data?.selectedId),
	);
	const provider = $derived(authProviderOf(instance));
	const account = $derived(
		provider === "epic"
			? accounts.find((a) => a.accountId === instance.launchOptions.auth?.accountId)
			: undefined,
	);
	// Older builds sign in themselves, and so do other login servers.
	const hasSignIn = $derived(instance.version === "8.1" && !server);
	const signInOptions: QuickSettingOption[] = $derived([
		{
			value: "hirez",
			title: m.wizard_login_hirez(),
			hint: m.instance_sign_in_hirez_hint(),
		},
		{
			value: "steam",
			title: m.wizard_login_steam(),
			hint: m.instance_sign_in_steam_hint(),
		},
		{
			value: "epic",
			title: m.wizard_login_epic(),
			hint: defaultAccount
				? m.instance_sign_in_default_as({ name: defaultAccount.displayName })
				: accountsQuery.data && accounts.length === 0
					? m.instance_sign_in_no_accounts()
					: m.instance_sign_in_epic_hint(),
		},
		...(accounts.length > 1
			? accounts.map((a) => ({
					value: `epic:${a.accountId}`,
					title: a.displayName,
					hint: m.wizard_login_epic(),
				}))
			: []),
	]);
	const signInText = $derived.by(() => {
		if (account) return account.displayName;
		const name = {
			hirez: m.wizard_login_hirez,
			steam: m.wizard_login_steam,
			epic: m.wizard_login_epic,
		};
		return m.instance_chip_sign_in({ name: name[provider]() });
	});

	function selectSignIn(value: string): boolean {
		if (value === "hirez" || value === "steam") {
			updateLaunchOptions(instance, { auth: { provider: value } });
			return false;
		}
		const accountId = value.startsWith("epic:") ? value.slice("epic:".length) : undefined;
		updateLaunchOptions(instance, { auth: { provider: "epic", accountId } });
		if (!accountsQuery.data || accounts.length > 0) return false;
		openEpicLogin();
		return true;
	}

	// ---- Platform ----

	const platformsQuery = createInstancePlatformsQuery(() => gameFolderOf(instance.path));
	const platform = $derived(instance.launchOptions.platform ?? "Win64");
	const platformHints: Record<InstancePlatform, () => string> = {
		Win64: m.instance_platform_win64,
		Win32: m.instance_platform_win32,
	};
	const platformOptions: QuickSettingOption[] = $derived(
		instancePlatforms.map((value) => {
			const found = platformsQuery.data ?? [];
			const missing = found.length > 0 && !found.includes(value);
			return {
				value,
				title: value,
				hint: missing ? m.instance_platform_missing() : platformHints[value](),
				disabled: missing,
			};
		}),
	);

	// ---- Launch arguments ----

	const args = $derived((instance.launchOptions.args ?? []).join(" "));
	// Passwords stay off the banner, which ends up in screenshots and streams.
	const masked = (list: string[]) =>
		list.map((arg) => arg.replace(/^(-user|-pass)=.*$/, "$1=••••")).join(" ");
	const maskedArgs = $derived(masked(instance.launchOptions.args ?? []));
	// The active preset's arguments run ahead of the instance's own; they are edited in Presets.
	const preset = $derived(activePreset(instance));
	const presetArgs = $derived(masked(preset?.args ?? []));
	const argsTitle = $derived(
		presetArgs
			? `${preset?.title || m.instance_preset_untitled()}: ${presetArgs}\n${m.instance_presets_hint()}`
			: m.instance_space_separated(),
	);
	let draft = $state<string | null>(null);

	function focusEnd(input: HTMLInputElement) {
		input.focus();
		input.setSelectionRange(input.value.length, input.value.length);
		input.scrollLeft = input.scrollWidth;
	}

	function saveArgs() {
		if (draft !== null && draft.trim() !== args) {
			updateLaunchOptions(instance, { args: parseArgs(draft) });
		}
		draft = null;
	}
</script>

{#snippet serverIcon(value: string, size: number)}
	{@const iconUrl = loginServers.value.find((s) => s.id === value)?.rift?.iconUrl}
	{#if iconUrl}
		<img
			src={iconUrl}
			alt=""
			class="rounded object-cover"
			style="width: {size === 14 ? 16 : 24}px; height: {size === 14 ? 16 : 24}px;"
		/>
	{:else}
		<Icon icon={ServerIcon} {size} />
	{/if}
{/snippet}

{#snippet signInIcon(value: string, size: number)}
	<AuthLogo provider={value === "hirez" || value === "steam" ? value : "epic"} {size} />
{/snippet}

{#snippet platformIcon(_value: string, size: number)}
	<Icon icon={CpuIcon} {size} />
{/snippet}

<!-- What gets switched between launches, under the banner -->
<!-- One line at any width: the arguments give way first, down to their icon -->
<div class="flex min-w-0 items-center gap-1">
	<QuickSettingMenu
		label={m.instance_login_server_title()}
		text={m.instance_chip_server({ name: server?.name ?? m.instance_login_server_hirez() })}
		value={server?.id ?? OFFICIAL}
		options={serverOptions}
		icon={serverIcon}
		onselect={(value) =>
			updateLaunchOptions(instance, {
				loginServerId: value === OFFICIAL ? undefined : value,
			})}
		manage={{
			label: m.instance_chip_manage_servers(),
			onselect: () => void goto("/settings#login-servers"),
		}}
	/>
	{#if hasSignIn}
		<QuickSettingMenu
			label={m.instance_sign_in()}
			text={signInText}
			value={account ? `epic:${account.accountId}` : provider}
			options={signInOptions}
			icon={signInIcon}
			onselect={selectSignIn}
			manage={{
				label: m.instance_sign_in_manage(),
				onselect: () => void goto("/settings#epic-games"),
			}}
		/>
	{/if}
	{#if showPlatformAndArgs}
		<QuickSettingMenu
			label={m.instance_platform()}
			text={platform}
			value={platform}
			options={platformOptions}
			icon={platformIcon}
			rigid
			onselect={(value) =>
				updateLaunchOptions(instance, { platform: value as InstancePlatform })}
		/>
		<!-- The chip turns into its own field -->
		{#if draft === null}
			<button
				type="button"
				class={["min-w-8 flex-1 overflow-hidden", chipClass]}
				aria-label={m.instance_launch_arguments()}
				title={argsTitle}
				onclick={() => (draft = args)}
			>
				<Icon icon={TerminalIcon} size={14} class="shrink-0 opacity-80" />
				{#if presetArgs || maskedArgs}
					<span class="truncate font-mono">
						{#if presetArgs}<span class="text-base-content/50">{presetArgs}</span>{/if}
						{maskedArgs}
					</span>
				{:else}
					<span class="text-base-content/60">{m.instance_chip_no_args()}</span>
				{/if}
			</button>
		{:else}
			<label
				class="bg-base-100 ring-primary rounded-field flex h-7 min-w-24 flex-1 items-center gap-1.5 px-2 text-xs ring-2"
			>
				<Icon icon={TerminalIcon} size={14} class="shrink-0 opacity-80" />
				{#if presetArgs}
					<span
						class="text-base-content/50 max-w-1/2 shrink-0 truncate font-mono"
						title={argsTitle}>{presetArgs}</span
					>
				{/if}
				<input
					type="text"
					class="min-w-0 flex-1 bg-transparent font-mono font-medium outline-none"
					aria-label={m.instance_launch_arguments()}
					placeholder={m.instance_space_separated()}
					spellcheck="false"
					autocomplete="off"
					bind:value={draft}
					use:focusEnd
					onblur={saveArgs}
					onkeydown={(event) => {
						if (event.isComposing) return;
						if (event.key === "Enter") saveArgs();
						else if (event.key === "Escape") draft = null;
					}}
				/>
			</label>
		{/if}
	{/if}
	<div class="ml-auto flex min-w-0">
		<InstanceFolderMenu {instance} {isRunning} />
	</div>
</div>
