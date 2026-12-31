<script lang="ts">
	import { goto } from "$app/navigation";
	import {
		BookOpen,
		Check,
		Cpu,
		ExternalLink,
		FolderOpen,
		Layers,
		Palette,
		RefreshCw,
		Rocket,
		RotateCcw,
		Save,
		Server,
		ShieldCheck,
		SlidersHorizontal,
		Trash,
		Wrench,
	} from "@lucide/svelte";
	import { onMount, untrack } from "svelte";
	import DeleteInstanceDialog from "$lib/components/library/DeleteInstanceDialog.svelte";
	import LoginMethodPicker from "$lib/components/library/LoginMethodPicker.svelte";
	import ActionRow from "$lib/components/ui/ActionRow.svelte";
	import AuthLogo from "$lib/components/ui/AuthLogo.svelte";
	import PaladinsIcon from "$lib/components/ui/PaladinsIcon.svelte";
	import Panel from "$lib/components/ui/Panel.svelte";
	import SectionNav from "$lib/components/ui/SectionNav.svelte";
	import { SectionTracker, type PageSection } from "$lib/components/ui/sections.svelte";
	import { deleteInstance } from "$lib/core/instance-delete";
	import { manifestIdOf, runSetup, verifyFiles } from "$lib/core/instance-maintenance";
	import versions from "$lib/data/versions.json";
	import { isGameRunning } from "$lib/mods/installQueue.svelte";
	import { relativeDate } from "$lib/mods/listing";
	import { pendingInstalls } from "$lib/mods/pendingInstalls.svelte";
	import { m } from "$lib/paraglide/messages";
	import { getLocale } from "$lib/paraglide/runtime";
	import { open as openDialog, openUrl } from "$lib/platform/api";
	import { createEpicAccountsQuery } from "$lib/queries/epic";
	import { createInstancePlatformsQuery } from "$lib/queries/instance";
	import { createMigrateModsMutation, createModsQuery } from "$lib/queries/mods";
	import { WIKI_BASE_URL } from "$lib/rigby/constants";
	import { openEpicLogin } from "$lib/stores/epic.svelte";
	import {
		instancesSharing,
		sharesGameFolder,
		updateInstance,
	} from "$lib/stores/instance.svelte";
	import { loginServers } from "$lib/stores/login-servers.svelte";
	import { addToast } from "$lib/stores/ui.svelte";
	import {
		instancePlatforms,
		modStorageFormats,
		type AuthProvider,
		type Instance,
		type InstanceAuth,
		type InstancePlatform,
		type ModStorageFormat,
	} from "$lib/types/instance";
	import { parseArgs } from "$lib/utils/args";
	import { getContrastColor, getInstanceColor } from "$lib/utils/color";
	import { gameFolderOf } from "$lib/utils/gameFolder";
	import { patchOf } from "$lib/utils/versions";

	interface Props {
		/** The page keys this component on the instance id, so the fields load from it once */
		instance: Instance;
		isRunning: boolean;
	}

	let { instance, isRunning }: Props = $props();

	const colorPresets = [
		"#ef4444",
		"#f97316",
		"#f59e0b",
		"#10b981",
		"#06b6d4",
		"#3b82f6",
		"#6366f1",
		"#8b5cf6",
		"#ec4899",
		"#6b7280",
	];

	const platformHints: Record<InstancePlatform, () => string> = {
		Win64: m.instance_platform_win64,
		Win32: m.instance_platform_win32,
	};

	const sections: PageSection[] = $derived([
		{ id: "general", title: m.settings_general(), icon: SlidersHorizontal },
		{ id: "appearance", title: m.settings_appearance(), icon: Palette },
		{ id: "launching", title: m.settings_launching(), icon: Rocket },
		{ id: "mods", title: m.instance_mod_storage_title(), icon: Layers },
		{ id: "maintenance", title: m.instance_maintenance(), icon: Wrench },
		{ id: "remove", title: m.instance_remove_title(), icon: Trash, tone: "danger" },
	]);
	const tracker = new SectionTracker(() => sections);

	let editName = $state("");
	let editVersion = $state("");
	let editPath = $state("");
	let editPlatform = $state<InstancePlatform>("Win64");
	let editArgsText = $state("");
	let editLoginServerId = $state("");
	let editColor = $state("");
	// Hi-Rez (the default) and Steam leave the login to the client; Epic gets an exchange code.
	let editAuth = $state<AuthProvider>("hirez");
	let editEpicAccount = $state("");

	const authHints: Record<AuthProvider, () => string> = {
		steam: m.instance_sign_in_steam_hint,
		epic: m.instance_sign_in_epic_hint,
		hirez: m.instance_sign_in_hirez_hint,
	};

	/**
	 * Absent on instances made before the switch, and on those an older launcher made
	 * with `-steam`/`-epic` in the arguments.
	 * @param i - The instance whose sign-in is read.
	 * @returns The provider its cards show selected.
	 */
	const defaultAuthProvider = (i: Instance): AuthProvider => {
		const args = i.launchOptions?.args ?? [];
		return (
			i.launchOptions?.auth?.provider ??
			(args.includes("-epic") ? "epic" : args.includes("-steam") ? "steam" : "hirez")
		);
	};

	const fieldsOf = (i: Instance) =>
		JSON.stringify({
			label: i.label,
			version: i.version ?? "",
			path: i.path,
			color: getInstanceColor(i),
			platform: i.launchOptions?.platform ?? "Win64",
			args: i.launchOptions?.args ?? [],
			loginServerId: i.launchOptions?.loginServerId ?? "",
			auth: i.launchOptions?.auth ?? null,
		});
	const stored = $derived(fieldsOf(instance));
	// What the form last loaded or saved; a stored value that is neither was changed elsewhere.
	let known = "";

	function syncFromInstance() {
		editName = instance.label;
		editVersion = instance.version || "";
		editPath = gameFolderOf(instance.path);
		editPlatform = instance.launchOptions?.platform ?? "Win64";
		editArgsText = (instance.launchOptions?.args ?? []).join(" ");
		editLoginServerId = instance.launchOptions?.loginServerId ?? "";
		editAuth = defaultAuthProvider(instance);
		editEpicAccount = instance.launchOptions?.auth?.accountId ?? "";
		editColor = getInstanceColor(instance);
		known = stored;
	}
	syncFromInstance();

	// E.g. setup adding the shooting range argument: take it in rather than save over it.
	$effect(() => {
		if (stored !== known) untrack(syncFromInstance);
	});

	/**
	 * The picker's choice as it is stored; older builds sign in themselves, so they get none.
	 * @returns The auth to store, or undefined to leave it to the client.
	 */
	function instanceAuth(): InstanceAuth | undefined {
		if (instance.version !== "8.1") return undefined;
		return editAuth === "epic"
			? { provider: "epic", accountId: editEpicAccount || undefined }
			: { provider: editAuth };
	}

	// The field shows the game folder; an added instance keeps its own folder inside it.
	const pathIn = (gameFolder: string) =>
		gameFolder && gameFolder + instance.path.slice(gameFolderOf(instance.path).length);

	function buildUpdates() {
		const auth = instanceAuth();
		const args = parseArgs(editArgsText);
		return {
			label: editName.trim() || instance.label,
			version: editVersion.trim(),
			path: pathIn(editPath),
			color: editColor,
			launchOptions: {
				...instance.launchOptions,
				platform: editPlatform,
				loginServerId: editLoginServerId || undefined,
				// The picker owns these two switches now; a leftover copy would be passed twice.
				args: auth ? args.filter((arg) => arg !== "-steam" && arg !== "-epic") : args,
				auth,
			},
		};
	}

	// Auto-save: edits are written shortly after they stop changing, and on leaving the tab.
	let pending: { id: string; updates: ReturnType<typeof buildUpdates>; fields: string } | null =
		null;
	let pendingTimer: ReturnType<typeof setTimeout> | undefined;

	function flush() {
		clearTimeout(pendingTimer);
		if (!pending) return;
		known = pending.fields;
		updateInstance(pending.id, pending.updates);
		pending = null;
	}

	onMount(() => flush);

	$effect(() => {
		const updates = buildUpdates();
		const fields = fieldsOf({ ...instance, ...updates });
		clearTimeout(pendingTimer);
		// Edited and back again before the write: nothing to save, not the edit in between.
		if (fields === stored) {
			pending = null;
			return;
		}
		pending = { id: instance.id, updates, fields };
		pendingTimer = setTimeout(flush, 400);
	});

	const patch = $derived(patchOf(editVersion.trim()));
	const versionHint = $derived.by(() => {
		if (!patch) return m.instance_version_unknown();
		const released = new Date(patch.date).toLocaleDateString(getLocale(), {
			month: "long",
			year: "numeric",
		});
		return `${m.library_patch_named({ version: patch.version, name: patch.name })} · ${released}`;
	});

	const contrast = $derived(getContrastColor(editColor));
	const defaultColor = $derived(
		getInstanceColor({
			...instance,
			label: editName.trim() || instance.label,
			color: undefined,
		}),
	);
	const customColor = $derived(!colorPresets.includes(editColor.toLowerCase()));

	async function handleBrowse() {
		const result = await openDialog({
			directory: true,
			multiple: false,
			title: m.settings_select_instance_folder(),
		});
		if (result) {
			editPath = result;
		}
	}

	const platformsQuery = createInstancePlatformsQuery(() => editPath);
	const availablePlatforms = $derived(
		(editPath ? platformsQuery.data : undefined) ?? ([] as InstancePlatform[]),
	);

	$effect(() => {
		if (!availablePlatforms.length) return;
		if (!availablePlatforms.includes(editPlatform)) {
			editPlatform = availablePlatforms[0] ?? "Win64";
		}
	});

	const modsQuery = createModsQuery(() => pathIn(editPath));
	const mods = $derived(modsQuery.data ?? []);
	const enabledMods = $derived(mods.filter((mod) => mod.Enabled).length);
	const unmigratedV2Count = $derived(
		mods.filter((mod) => mod.Kind === "V2" && mod.Loader !== "V3").length,
	);
	const v3Count = $derived(mods.filter((mod) => mod.Loader === "V3").length);
	const isMixedStorage = $derived(unmigratedV2Count > 0 && v3Count > 0);
	const activeModStorage = $derived<ModStorageFormat | "mixed">(
		isMixedStorage
			? "mixed"
			: v3Count > 0
				? "v3"
				: unmigratedV2Count > 0
					? "v2"
					: (instance.modStorageFormat ?? "v3"),
	);
	const modStorageLabels: Record<ModStorageFormat, { title: () => string; hint: () => string }> =
		{
			v3: { title: m.instance_mod_storage_v3, hint: m.instance_mod_storage_v3_hint },
			v2: { title: m.instance_mod_storage_v2, hint: m.instance_mod_storage_v2_hint },
		};
	const migrateMutation = createMigrateModsMutation();
	const isMigrating = $derived(
		pendingInstalls.value.some(
			(p) => p.gamePath === instance.path && p.operation === "migrate",
		),
	);

	async function selectModStorage(target: ModStorageFormat) {
		if (isMigrating || isRunning || phase !== "prepared") return;
		const countToMigrate = target === "v3" ? unmigratedV2Count : v3Count;
		if (countToMigrate === 0) {
			if (instance.modStorageFormat !== target) {
				updateInstance(instance.id, { modStorageFormat: target });
			}
			return;
		}
		try {
			const res = await migrateMutation.mutateAsync({
				gamePath: instance.path,
				count: countToMigrate,
				to: target,
			});
			addToast({ message: res.Message, tone: "success" });
		} catch (error) {
			const message = error instanceof Error ? error.message : String(error);
			addToast({ message, tone: "error", duration: 0 });
		}
	}

	// The Epic account picker needs the accounts the launcher holds.
	const epicAccountsQuery = createEpicAccountsQuery();
	const epicAccounts = $derived(epicAccountsQuery.data);
	const availableLoginServers = $derived(loginServers.value);
	// Removing a saved login server falls back to Hi-Rez for instances that selected it.
	$effect(() => {
		if (
			editLoginServerId &&
			!loginServers.value.some((server) => server.id === editLoginServerId)
		) {
			editLoginServerId = "";
		}
	});
	// An account removed in Settings since this instance picked it falls back to the default.
	$effect(() => {
		const list = epicAccountsQuery.data;
		if (editAuth !== "epic" || !list) return;
		if (editEpicAccount && !list.accounts.some((a) => a.accountId === editEpicAccount)) {
			editEpicAccount = "";
		}
	});

	/**
	 * The display name of an account the launcher holds.
	 * @param accountId - The account id, or null/undefined for none.
	 * @returns The name, or null when it is not a signed-in account.
	 */
	const epicName = (accountId: string | null | undefined) =>
		accountId
			? (epicAccounts?.accounts.find((a) => a.accountId === accountId)?.displayName ?? null)
			: null;

	const phase = $derived(instance.state.type);
	// Both write into the game folder, so neither while it is in use.
	const maintenanceBlocked = $derived(
		instancesSharing(instance.path).some((i) => isGameRunning(i.path)) || phase !== "prepared",
	);
	const canVerify = $derived(!!(instance.path && manifestIdOf(instance)));

	function handleSetup() {
		flush();
		void runSetup(instance);
	}

	function handleVerify() {
		flush();
		if (verifyFiles(instance)) void goto("/downloads");
	}

	let removeOpen = $state(false);

	const storedPatch = $derived(patchOf(instance.version));
	const wikiReference = $derived(storedPatch?.wikiReference);
	const released = $derived(
		storedPatch
			? new Date(storedPatch.date).toLocaleDateString(getLocale(), {
					month: "short",
					year: "numeric",
				})
			: "–",
	);
	const lastPlayed = $derived.by(() => {
		if (isRunning) return m.library_badge_running();
		if (!instance.lastPlayedAt) return m.instance_never_played();
		return relativeDate(new Date(instance.lastPlayedAt).toISOString());
	});
</script>

<div
	class="@container min-h-0 flex-1 overflow-y-auto"
	onscroll={tracker.track}
	onscrollend={tracker.settle}
	onwheel={tracker.settle}
>
	<div
		class="mx-auto grid w-full max-w-6xl items-start gap-4 px-4 py-6 @3xl:grid-cols-[minmax(0,1fr)_18rem]"
	>
		<div class="flex min-w-0 flex-col gap-4">
			<Panel {...tracker.panel("general")}>
				<div class="grid items-start gap-3 @lg:grid-cols-2">
					<label class="flex flex-col gap-1">
						<span class="text-base-content/60 text-xs">{m.instance_name()}</span>
						<input
							type="text"
							class="input input-sm w-full"
							bind:value={editName}
							placeholder={instance.label}
						/>
					</label>
					<div class="flex flex-col gap-1">
						<label for="instance-version" class="text-base-content/60 text-xs"
							>{m.instance_version()}</label
						>
						<input
							id="instance-version"
							type="text"
							list="instance-patches"
							class="input input-sm w-full font-mono"
							spellcheck="false"
							bind:value={editVersion}
							placeholder="8.1"
						/>
						<datalist id="instance-patches">
							{#each versions as v (v.id)}
								<option value={v.version}>{v.name}</option>
							{/each}
						</datalist>
						<p class={["text-xs", patch ? "text-base-content/60" : "text-warning"]}>
							{versionHint}
						</p>
					</div>
					<div class="flex flex-col gap-1 @lg:col-span-2">
						<label for="instance-path" class="text-base-content/60 text-xs"
							>{m.instance_installation_path()}</label
						>
						<div class="join w-full">
							<input
								id="instance-path"
								type="text"
								class="input input-sm join-item min-w-0 flex-1 font-mono"
								spellcheck="false"
								bind:value={editPath}
							/>
							<button
								type="button"
								class="btn btn-sm join-item"
								onclick={handleBrowse}
							>
								<FolderOpen size={14} />
								{m.common_browse()}
							</button>
						</div>
					</div>
				</div>
			</Panel>

			<Panel {...tracker.panel("appearance")}>
				{#snippet aside()}
					<button
						type="button"
						class="btn btn-ghost btn-xs"
						disabled={editColor === defaultColor}
						onclick={() => (editColor = defaultColor)}
					>
						<RotateCcw size={12} />
						{m.instance_reset_color()}
					</button>
				{/snippet}
				<div class="flex flex-wrap items-center gap-x-4 gap-y-3">
					<!-- The instance as the library lists it -->
					<div
						class="bg-base-100 border-base-300 rounded-field flex min-w-0 flex-1 basis-56 items-center gap-3 border p-3"
					>
						<span
							class="rounded-field flex size-10 shrink-0 items-center justify-center text-[11px] font-bold tabular-nums transition-colors"
							style="background-color: {editColor}; color: {contrast};"
						>
							{#if editVersion.trim()}
								{editVersion.trim()}
							{:else}
								<PaladinsIcon size={28} color={contrast} />
							{/if}
						</span>
						<span class="min-w-0 truncate text-sm font-semibold"
							>{editName.trim() || instance.label}</span
						>
					</div>
					<div class="flex flex-wrap items-center gap-2">
						<div
							class="flex flex-wrap items-center gap-2"
							role="radiogroup"
							aria-label={m.instance_color()}
						>
							{#each colorPresets as preset (preset)}
								{@const active = editColor.toLowerCase() === preset}
								<button
									type="button"
									role="radio"
									aria-checked={active}
									aria-label={preset}
									title={preset}
									class={[
										"flex size-7 cursor-pointer items-center justify-center rounded-full transition-transform hover:scale-110 active:scale-95",
										active &&
											"ring-base-content/50 ring-offset-base-200 ring-2 ring-offset-2",
									]}
									style="background-color: {preset}; color: {getContrastColor(
										preset,
									)};"
									onclick={() => (editColor = preset)}
								>
									{#if active}<Check size={14} />{/if}
								</button>
							{/each}
						</div>
						<label
							class={[
								"relative flex size-7 cursor-pointer items-center justify-center rounded-full transition-transform hover:scale-110",
								customColor &&
									"ring-base-content/50 ring-offset-base-200 ring-2 ring-offset-2",
							]}
							style={customColor
								? `background-color: ${editColor}; color: ${contrast};`
								: "background: conic-gradient(#ef4444, #f59e0b, #10b981, #06b6d4, #6366f1, #ec4899, #ef4444);"}
							title={m.instance_color_custom()}
						>
							{#if customColor}<Check size={14} />{/if}
							<input
								type="color"
								class="absolute inset-0 size-full cursor-pointer opacity-0"
								aria-label={m.instance_color_custom()}
								bind:value={editColor}
							/>
						</label>
					</div>
				</div>
			</Panel>

			<Panel {...tracker.panel("launching")}>
				<div class="flex flex-col gap-3">
					<div class="flex flex-col gap-1">
						<span id="instance-login-server-label" class="text-base-content/60 text-xs"
							>{m.instance_login_server_title()}</span
						>
						<div
							class="flex flex-col gap-2"
							role="radiogroup"
							aria-labelledby="instance-login-server-label"
						>
							<div
								class={[
									"bg-base-100 rounded-field flex items-center gap-3 border px-3 py-2",
									!editLoginServerId
										? "border-primary ring-primary/20 ring-2"
										: "border-base-300",
								]}
							>
								<input
									id={`instance-login-server-hirez-${instance.id}`}
									type="radio"
									class="radio radio-sm shrink-0"
									name={`instance-login-server-${instance.id}`}
									checked={!editLoginServerId}
									aria-label={m.instance_login_server_use_hirez()}
									onchange={() => (editLoginServerId = "")}
								/>
								<label
									for={`instance-login-server-hirez-${instance.id}`}
									class="flex min-w-0 flex-1 cursor-pointer items-center gap-3"
								>
									<span
										class={[
											"flex size-8 shrink-0 items-center justify-center rounded-full transition-colors",
											!editLoginServerId
												? "bg-primary/15 text-primary"
												: "bg-base-300 text-base-content/60",
										]}
									>
										<AuthLogo provider="hirez" size={16} />
									</span>
									<span class="min-w-0 flex-1">
										<span class="block text-sm font-medium">
											{m.instance_login_server_hirez()}
										</span>
										<span class="text-base-content/60 block text-xs">
											{m.instance_login_server_hirez_desc()}
										</span>
									</span>
								</label>
							</div>
							{#each availableLoginServers as loginServer (loginServer.id)}
								{@const selected = editLoginServerId === loginServer.id}
								<div
									class={[
										"bg-base-100 rounded-field flex items-center gap-3 border px-3 py-2",
										selected
											? "border-primary ring-primary/20 ring-2"
											: "border-base-300",
									]}
								>
									<input
										id={`instance-login-server-${loginServer.id}-${instance.id}`}
										type="radio"
										class="radio radio-sm shrink-0"
										name={`instance-login-server-${instance.id}`}
										checked={selected}
										aria-label={m.instance_login_server_use_saved({
											name: loginServer.name,
										})}
										onchange={() => (editLoginServerId = loginServer.id)}
									/>
									<label
										for={`instance-login-server-${loginServer.id}-${instance.id}`}
										class="flex min-w-0 flex-1 cursor-pointer items-center gap-3"
									>
										{#if loginServer.rift?.iconUrl}
											<img
												src={loginServer.rift.iconUrl}
												alt=""
												class="size-8 shrink-0 rounded object-cover"
											/>
										{:else}
											<span
												class={[
													"flex size-8 shrink-0 items-center justify-center rounded-full transition-colors",
													selected
														? "bg-primary/15 text-primary"
														: "bg-base-300 text-base-content/60",
												]}
											>
												<Server size={16} />
											</span>
										{/if}
										<span class="min-w-0 flex-1">
											<span class="block truncate text-sm font-medium">
												{loginServer.name}
											</span>
											{#if loginServer.rift?.description}
												<span
													class="text-base-content/70 block truncate text-xs"
												>
													{loginServer.rift.description}
												</span>
											{/if}
											<span
												class="text-base-content/60 block truncate font-mono text-xs"
											>
												{loginServer.baseUrl}
											</span>
										</span>
									</label>
								</div>
							{/each}
						</div>
						{#if availableLoginServers.length === 0}
							<p class="text-base-content/60 text-xs">
								{m.instance_login_server_no_saved()}
								<button
									type="button"
									class="link"
									onclick={() => void goto("/settings")}
									>{m.settings_title()}</button
								>
							</p>
						{/if}
					</div>

					<div class="flex flex-col gap-1">
						<span id="instance-platform-label" class="text-base-content/60 text-xs"
							>{m.instance_platform()}</span
						>
						<div
							class="grid gap-2 @md:grid-cols-2"
							role="radiogroup"
							aria-labelledby="instance-platform-label"
						>
							{#each instancePlatforms as platform (platform)}
								{@const available =
									availablePlatforms.length === 0 ||
									availablePlatforms.includes(platform)}
								{@const active = editPlatform === platform}
								<button
									type="button"
									role="radio"
									aria-checked={active}
									disabled={!available}
									class={[
										"bg-base-100 rounded-field flex items-center gap-3 border p-3 text-left transition-colors",
										active
											? "border-primary ring-primary/20 ring-2"
											: "border-base-300",
										!available && "opacity-50",
										available &&
											!active &&
											"hover:border-primary/50 cursor-pointer",
									]}
									onclick={() => (editPlatform = platform)}
								>
									<span
										class={[
											"flex size-8 shrink-0 items-center justify-center rounded-full transition-colors",
											active
												? "bg-primary/15 text-primary"
												: "bg-base-300 text-base-content/60",
										]}><Cpu size={16} /></span
									>
									<span class="min-w-0 flex-1">
										<span class="block text-sm font-medium">{platform}</span>
										<span class="text-base-content/60 block text-xs">
											{available
												? platformHints[platform]()
												: m.instance_platform_missing()}
										</span>
									</span>
									<Check
										size={14}
										class={["shrink-0", active ? "text-primary" : "invisible"]}
									/>
								</button>
							{/each}
						</div>
					</div>
					{#if instance.version === "8.1" && !editLoginServerId}
						<div class="flex flex-col gap-1">
							<LoginMethodPicker
								bind:value={editAuth}
								label={m.instance_sign_in()}
								note=""
								hints={authHints}
							/>
							{#if editAuth === "epic"}
								<div class="flex flex-col gap-1">
									{#if (epicAccounts?.accounts.length ?? 0) > 1}
										<select
											class="select select-sm w-full"
											aria-label={m.instance_sign_in_epic_account()}
											bind:value={editEpicAccount}
										>
											<option value=""
												>{m.instance_sign_in_default_account()}</option
											>
											{#each epicAccounts?.accounts ?? [] as account (account.accountId)}
												<option value={account.accountId}
													>{account.displayName}</option
												>
											{/each}
										</select>
									{/if}
									{#if epicAccounts}
										<p
											class="text-base-content/60 flex flex-wrap items-center gap-1 text-xs"
										>
											{#if epicAccounts.accounts.length === 0}
												<span>{m.instance_sign_in_no_accounts()}</span>
												<button
													type="button"
													class="link"
													onclick={() => openEpicLogin()}
												>
													{m.settings_epic_add()}
												</button>
											{:else if editEpicAccount}
												{m.instance_sign_in_as({
													name: epicName(editEpicAccount) ?? "",
												})}
											{:else}
												{m.instance_sign_in_default_as({
													name: epicName(epicAccounts.selectedId) ?? "",
												})}
											{/if}
											<a class="link" href="/settings#epic-games">
												{m.instance_sign_in_manage()}
											</a>
										</p>
									{/if}
								</div>
							{/if}
						</div>
					{/if}
					<div class="flex flex-col gap-1">
						<label for="instance-args" class="text-base-content/60 text-xs"
							>{m.instance_launch_arguments()}</label
						>
						<input
							id="instance-args"
							type="text"
							class="input input-sm w-full font-mono"
							spellcheck="false"
							bind:value={editArgsText}
						/>
						<p class="text-base-content/60 text-xs">{m.instance_space_separated()}</p>
					</div>
				</div>
			</Panel>

			<Panel {...tracker.panel("mods")}>
				<div class="flex flex-col gap-2">
					<div
						class="grid gap-2 @md:grid-cols-2"
						role="radiogroup"
						aria-label={m.instance_mod_storage_title()}
					>
						{#each modStorageFormats as format (format)}
							{@const active = activeModStorage === format}
							{@const blocked = format === "v2" && sharesGameFolder(instance.path)}
							{@const disabled =
								isMigrating || isRunning || phase !== "prepared" || blocked}
							<button
								type="button"
								role="radio"
								aria-checked={active}
								{disabled}
								class={[
									"bg-base-100 rounded-field flex items-start gap-3 border p-3 text-left transition-colors",
									active
										? "border-primary ring-primary/20 ring-2"
										: "border-base-300",
									disabled && "opacity-50",
									!disabled &&
										!active &&
										"hover:border-primary/50 cursor-pointer",
								]}
								onclick={() => void selectModStorage(format)}
							>
								<span
									class={[
										"flex size-8 shrink-0 items-center justify-center rounded-full transition-colors",
										active
											? "bg-primary/15 text-primary"
											: "bg-base-300 text-base-content/60",
									]}><Layers size={16} /></span
								>
								<span class="min-w-0 flex-1">
									<span class="block text-sm font-medium">
										{modStorageLabels[format].title()}
									</span>
									<span class="text-base-content/60 block text-xs">
										{blocked
											? m.instance_mod_storage_v2_shared()
											: modStorageLabels[format].hint()}
									</span>
								</span>
								<Check
									size={14}
									class={["mt-1 shrink-0", active ? "text-primary" : "invisible"]}
								/>
							</button>
						{/each}
					</div>
					{#if isMixedStorage}
						<p class="text-warning text-xs">{m.instance_mod_storage_mixed()}</p>
					{/if}
				</div>
			</Panel>

			<Panel {...tracker.panel("maintenance")}>
				<div class="flex flex-col gap-2">
					<ActionRow
						icon={RefreshCw}
						title={m.instance_setup_title()}
						hint={m.instance_setup_hint()}
					>
						<button
							type="button"
							class="btn btn-sm shrink-0"
							disabled={maintenanceBlocked}
							onclick={handleSetup}
						>
							{#if phase === "setup"}
								<span class="loading loading-spinner loading-xs"></span>
							{/if}
							{m.instancemenu_run_setup()}
						</button>
					</ActionRow>
					<ActionRow
						icon={ShieldCheck}
						title={m.instance_verify_title()}
						hint={canVerify ? m.instance_verify_hint() : m.instance_verify_unknown()}
					>
						<button
							type="button"
							class="btn btn-sm shrink-0"
							disabled={maintenanceBlocked || !canVerify}
							onclick={handleVerify}
						>
							{m.instancemenu_verify()}
						</button>
					</ActionRow>
				</div>
			</Panel>

			<Panel {...tracker.panel("remove")}>
				<p class="text-base-content/70 mb-3 text-sm">{m.instance_remove_hint()}</p>
				<button
					type="button"
					class="btn btn-error btn-soft btn-sm"
					onclick={() => (removeOpen = true)}
				>
					<Trash size={14} />
					{m.common_remove()}…
				</button>
			</Panel>
		</div>

		<aside class="flex flex-col gap-3 @3xl:sticky @3xl:top-6">
			<div
				data-panel
				class="bg-base-200 border-base-300 rounded-box flex flex-col gap-3 border p-4"
			>
				<div class="@max-3xl:hidden">
					<SectionNav {tracker} />
				</div>
				{#if wikiReference}
					<button
						type="button"
						class="btn btn-sm w-full"
						onclick={() =>
							openUrl(
								`${WIKI_BASE_URL}${encodeURIComponent(wikiReference)}?fandom=allow`,
							)}
					>
						<BookOpen size={14} />
						{m.instancemenu_open_wiki()}
						<ExternalLink size={12} class="opacity-60" />
					</button>
				{/if}
				<p class="text-base-content/60 flex items-center gap-1 text-xs">
					<Save size={12} class="shrink-0" />
					{m.instance_autosave()}
				</p>
			</div>
			<dl
				data-panel
				class="bg-base-200 border-base-300 rounded-box grid grid-cols-2 gap-3 border p-4 text-sm"
			>
				<div class="min-w-0">
					<dt class="text-base-content/60 text-xs">{m.instance_fact_patch()}</dt>
					<dd class="truncate font-mono font-semibold" title={storedPatch?.name}>
						{instance.version || "–"}
					</dd>
				</div>
				<div class="min-w-0">
					<dt class="text-base-content/60 text-xs">{m.instance_fact_released()}</dt>
					<dd class="truncate font-semibold">{released}</dd>
				</div>
				<div class="min-w-0">
					<dt class="text-base-content/60 text-xs">{m.instance_content()}</dt>
					<dd
						class="truncate font-semibold tabular-nums"
						title={m.library_mods_enabled({ enabled: enabledMods, count: mods.length })}
					>
						{mods.length}
					</dd>
				</div>
				<div class="min-w-0">
					<dt class="text-base-content/60 text-xs">{m.instance_fact_played()}</dt>
					<dd
						class="truncate font-semibold"
						class:text-success={isRunning}
						title={instance.lastPlayedAt
							? new Date(instance.lastPlayedAt).toLocaleString()
							: undefined}
					>
						{lastPlayed}
					</dd>
				</div>
			</dl>
		</aside>
	</div>
</div>

<DeleteInstanceDialog
	bind:open={removeOpen}
	{instance}
	onconfirm={(mode) => deleteInstance(instance, mode)}
/>
