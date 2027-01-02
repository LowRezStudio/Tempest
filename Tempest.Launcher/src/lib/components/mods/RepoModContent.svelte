<script lang="ts">
	import {
		BoxIcon,
		Cancel01Icon,
		CheckIcon,
		ChevronDownIcon,
		ChevronLeftIcon,
		ChevronRightIcon,
		ClockIcon,
		DownloadIcon,
		ExternalLinkIcon,
		LifeBuoy,
		SmileIcon,
		SparklesIcon,
		StarIcon,
		TrashIcon,
		TriangleAlertIcon,
	} from "@hugeicons/core-free-icons";
	import ModFileTree from "$lib/components/mods/ModFileTree.svelte";
	import Icon from "$lib/components/ui/Icon.svelte";
	import {
		formatCount,
		formatDateTime,
		kindLabel,
		relativeDate,
		toneStrip,
		trustOf,
	} from "$lib/mods/listing";
	import {
		flushPendingModRemovals,
		isPendingModRemoval,
		queueModRemoval,
	} from "$lib/mods/pendingRemovals.svelte";
	import { deprecationOf, describeDeprecation, switchToReplacement } from "$lib/mods/replacement";
	import { openProseLink } from "$lib/mods/repoDetails";
	import { installFromRepo } from "$lib/mods/repoInstall";
	import { pickCompatibleInstance } from "$lib/mods/ui.svelte";
	import { holdModVersion } from "$lib/mods/updates.svelte";
	import { m } from "$lib/paraglide/messages";
	import { invoke, openUrl } from "$lib/platform/api";
	import { createAboutInfoQuery } from "$lib/queries/about";
	import { createRepoModQuery, createRepoVersionsQuery } from "$lib/queries/repo";
	import {
		describeRequirement,
		modDependencies,
		tempestRequirement,
		satisfies,
	} from "$lib/utils/deps";
	import { renderUntrustedMarkdown } from "$lib/utils/markdown";
	import { compareVersions, describeCompat, isCompatible } from "$lib/utils/version";
	import BugReportModal from "./BugReportModal.svelte";
	import RepoModIcon from "./RepoModIcon.svelte";
	import type { ModRecord } from "$lib/core/mods";
	import type { RepoVersion } from "$lib/queries/repo";

	interface Props {
		/** Whether the view is active/visible (gates repo queries & local icon lookup). */
		active?: boolean;
		modId: string | null;
		gamePath?: string;
		patch?: string;
		installedVersion?: string;
		isRunning?: boolean;
		installedMod?: ModRecord;
		/** Set by whoever opens it, e.g. straight to the versions from a mod's version */
		tab?: "readme" | "versions" | "files" | "delta-edits" | "lua-scripts";
		/** When true (inline viewport mode), renders the mod title as an <h1> in the header. */
		showHeading?: boolean;
		/** "modal" bleeds the banner flush to the dialog edges and pads the body underneath. */
		variant?: "page" | "modal";
		/** Optional handler when switching to a replacement mod (defaults to updating `modId`). */
		onSelectMod?: (modId: string) => void;
		/** Optional handler when a tag badge is clicked. */
		onFilterTag?: (tag: string) => void;
	}

	let {
		active = true,
		modId = $bindable(),
		gamePath,
		patch,
		installedVersion,
		isRunning = false,
		installedMod,
		tab = $bindable("readme"),
		showHeading = false,
		variant = "page",
		onSelectMod,
		onFilterTag,
	}: Props = $props();

	const modQuery = createRepoModQuery(
		() => modId,
		() => active,
	);
	const versionsQuery = createRepoVersionsQuery(
		() => modId,
		() => active,
	);

	let installing = $state<string | null>(null);
	let bugOpen = $state(false);
	let localIcon = $state<string | null>(null);
	let bannerLoaded = $state(false);

	const repoMod = $derived(modId ? (modQuery.data ?? null) : null);
	const isPendingRemoval = $derived(
		!!gamePath && !!installedMod && isPendingModRemoval(gamePath, installedMod.Id),
	);
	const effectiveInstalledVersion = $derived(isPendingRemoval ? undefined : installedVersion);
	const hasMod = $derived(!!repoMod || !!installedMod);
	const modalTitle = $derived(
		repoMod?.name ?? installedMod?.Name ?? modId ?? m.mod_details_title(),
	);
	const isModal = $derived(variant === "modal");

	$effect(() => {
		if (!active || repoMod || !installedMod || !gamePath || installedMod.Kind !== "V2") {
			localIcon = null;
			return;
		}
		let current = true;
		void invoke("mods:installed-icon", {
			gamePath,
			modId: installedMod.Id,
			storePath: installedMod.StorePath,
		})
			.then((icon) => {
				if (current) localIcon = icon;
			})
			.catch(() => {
				if (current) localIcon = null;
			});
		return () => {
			current = false;
		};
	});

	const readmeHtml = $derived(repoMod?.readme ? renderUntrustedMarkdown(repoMod.readme) : "");
	const isLocalReadmeMarkdown = $derived(
		installedMod?.Readme ? installedMod.Readme.toLowerCase().endsWith(".md") : false,
	);
	const localReadmeHtml = $derived(
		installedMod?.ReadmeContent && isLocalReadmeMarkdown
			? renderUntrustedMarkdown(installedMod.ReadmeContent)
			: "",
	);
	const versions = $derived((versionsQuery.data ?? []).filter((v) => v.status === "approved"));
	// The newest version for this patch: what the hero install card offers to install.
	const primaryVersion = $derived(
		versions.find((v) => isCompatible(v.compat, patch)) ??
			(versionsQuery.isPending &&
			repoMod?.latest &&
			isCompatible(repoMod.latest.compat, patch)
				? repoMod.latest
				: null),
	);
	const displayVersion = $derived(primaryVersion ?? repoMod?.latest ?? null);
	const banner = $derived(
		displayVersion?.assets?.banner ?? repoMod?.latest?.assets?.banner ?? null,
	);
	const screenshots = $derived(
		displayVersion?.assets?.screenshots ?? repoMod?.latest?.assets?.screenshots ?? [],
	);
	const trust = $derived(trustOf(displayVersion));

	$effect(() => {
		void banner?.url;
		bannerLoaded = false;
	});

	function watchBanner(img: HTMLImageElement) {
		if (img.complete && img.naturalWidth > 0) bannerLoaded = true;
	}

	const deltaPaths = $derived(
		(installedMod?.DeltaFiles ?? []).map((file) => {
			const normalized = file.replaceAll("\\", "/");
			const base = (gamePath ?? "").replaceAll("\\", "/").replace(/\/$/, "");
			if (!base || !normalized.toLowerCase().startsWith(`${base.toLowerCase()}/`)) {
				return normalized;
			}
			return normalized.slice(base.length + 1);
		}),
	);
	const luaRoot = $derived(
		installedMod
			? installedMod.StorePath
				? installedMod.StorePath.replaceAll("\\", "/")
				: `.tempest/v2/mods/${installedMod.Id}`
			: "",
	);
	const luaPaths = $derived(
		installedMod
			? (installedMod.LuaFiles ?? []).map(
					(file) => `${luaRoot}/${file.replaceAll("\\", "/")}`,
				)
			: [],
	);

	// Keep the active tab valid when switching between repo and local mods.
	$effect(() => {
		if (!active) return;
		if (tab === "versions" && !repoMod) {
			tab = "readme";
		} else if (
			tab === "files" &&
			!(installedMod && (installedMod.InstalledFiles?.length ?? 0) > 0)
		) {
			tab = "readme";
		} else if (tab === "delta-edits" && deltaPaths.length === 0) {
			tab = "readme";
		} else if (tab === "lua-scripts" && luaPaths.length === 0) {
			tab = "readme";
		}
	});

	// What the offered version needs: other mods (installed alongside) and a launcher version.
	const about = createAboutInfoQuery();
	const rawDeps = $derived(
		displayVersion?.dependencies ??
			(installedMod?.Dependencies ?? []).map((d) => ({
				id: d.Id,
				requirement: d.Requirement,
			})),
	);
	const requires = $derived(modDependencies(rawDeps));
	const needsTempest = $derived(tempestRequirement(rawDeps));
	const tempestTooOld = $derived(
		needsTempest !== undefined &&
			!!about.data?.appVersion &&
			!satisfies(about.data.appVersion, needsTempest),
	);
	const incompatible = $derived(
		displayVersion?.incompatible ??
			(installedMod?.Incompatible ?? []).map((d) => ({
				id: d.Id,
				requirement: d.Requirement,
			})),
	);
	const deprecation = $derived(deprecationOf(installedMod, repoMod ?? undefined));
	// Whether the AI band has more to show than its one line.
	const aiOpens = $derived.by(() => {
		const text = repoMod?.aiDisclosure ?? "";
		return text.length > 70 || text.includes("\n") || !!repoMod?.aiDisclosureLocked;
	});
	const sideText = $derived.by(() => {
		const side = displayVersion?.side ?? installedMod?.Side;
		if (side === "server") return m.repo_fact_side_server();
		if (side === "client") return m.repo_fact_side_client();
		if (side === "both") return m.repo_fact_side_both();
		return null;
	});
	const displayCompat = $derived.by(() => {
		if (!displayVersion) return "–";
		const c = describeCompat(displayVersion.compat);
		return c === "all" ? m.repo_any_patch() : c || "–";
	});
	const timelineVersions = $derived(versions.slice(0, 3));
	const olderVersionCount = $derived(Math.max(0, versions.length - 3));
	const showSidebar = $derived(
		!!repoMod ||
			!!installedMod?.Version ||
			requires.length > 0 ||
			needsTempest !== undefined ||
			incompatible.length > 0,
	);

	let switching = $state(false);

	async function useReplacement(replacement: string) {
		if (switching) return;
		if (!installedMod) {
			if (onSelectMod) onSelectMod(replacement);
			else modId = replacement;
			return;
		}
		if (!gamePath) return;
		switching = true;
		try {
			await switchToReplacement(gamePath, installedMod, replacement);
		} finally {
			switching = false;
		}
	}

	let shotIndex = $state(0);
	let lightboxOpen = $state(false);
	$effect(() => {
		void modId;
		void installedMod?.Id;
		shotIndex = 0;
		lightboxOpen = false;
	});

	function stepShot(delta: number) {
		if (screenshots.length <= 1) return;
		shotIndex = (shotIndex + delta + screenshots.length) % screenshots.length;
	}

	function handleLightboxKey(event: KeyboardEvent) {
		if (!lightboxOpen) return;
		if (event.key === "Escape") {
			event.preventDefault();
			event.stopPropagation();
			lightboxOpen = false;
		} else if (event.key === "ArrowLeft") {
			event.preventDefault();
			stepShot(-1);
		} else if (event.key === "ArrowRight") {
			event.preventDefault();
			stepShot(1);
		}
	}

	function action(v: RepoVersion): "installed" | "update" | "downgrade" | "install" {
		if (!effectiveInstalledVersion) return "install";
		const d = compareVersions(v.version, effectiveInstalledVersion);
		return d === 0 ? "installed" : d > 0 ? "update" : "downgrade";
	}

	async function install(v: RepoVersion) {
		if (installing || !modId) return;
		let targetPath = gamePath;
		if (!targetPath) {
			const target = await pickCompatibleInstance({ compat: v.compat });
			if (!target) return;
			targetPath = target.path;
		}
		installing = v.version;
		try {
			await flushPendingModRemovals(targetPath);
			const going = !!gamePath && action(v) === "downgrade";
			const outcome = await installFromRepo(
				targetPath,
				modId,
				v.version,
				repoMod?.name ?? modId,
				{ replace: !!gamePath && !!effectiveInstalledVersion, sha256: v.sha256 },
			);
			if (going && (outcome.status === "installed" || outcome.status === "queued")) {
				holdModVersion(targetPath, modId, v.version);
			}
		} finally {
			installing = null;
		}
	}

	function uninstall() {
		if (!gamePath || !installedMod || isRunning) return;
		queueModRemoval(gamePath, installedMod);
	}

	const fmtSize = (n: number) =>
		n < 1024 ** 2 ? `${(n / 1024).toFixed(0)} KB` : `${(n / 1024 ** 2).toFixed(1)} MB`;
</script>

{#if modId && modQuery.isPending && !installedMod}
	<div class="flex h-48 items-center justify-center">
		<span class="loading loading-spinner loading-lg opacity-30"></span>
	</div>
{:else if !hasMod}
	<div class={isModal ? "p-6" : ""}>
		<p class="text-error text-sm">{m.repo_unreachable()}</p>
	</div>
{:else}
	{@const primary = primaryVersion}
	<div class="@container flex flex-col">
		<!-- Hero banner header matching mods.lowrezstudio.com, compacted for the launcher window -->
		<section
			class="relative overflow-hidden {isModal
				? repoMod?.aiDisclosure
					? ''
					: 'border-base-300 border-b'
				: repoMod?.aiDisclosure
					? 'rounded-t-box'
					: 'rounded-box'} {banner
				? 'bg-base-300'
				: 'from-base-200 to-base-300 bg-linear-to-br ' +
					(isModal ? '' : 'inset-ring-base-300 inset-ring')} flex {isModal
				? 'min-h-32 pt-10 @lg:h-36'
				: 'min-h-36 pt-8 @lg:h-44 @lg:pt-0'} flex-col justify-end"
		>
			{#if banner}
				<img
					src={banner.url}
					alt=""
					use:watchBanner
					onload={() => (bannerLoaded = true)}
					onerror={() => (bannerLoaded = true)}
					class="absolute inset-0 h-full w-full object-cover transition-opacity duration-300"
					class:opacity-0={!bannerLoaded}
				/>
				<div
					class="from-base-100 via-base-100/75 to-base-100/10 absolute inset-0 bg-gradient-to-t"
				></div>
			{/if}

			<div
				class="relative flex flex-wrap items-end gap-x-3 gap-y-2.5 p-4 @lg:flex-nowrap @lg:gap-3.5"
			>
				{#if repoMod}
					<RepoModIcon
						mod={repoMod}
						size={56}
						class="ring-base-100 shadow-sm ring-2 sm:ring-[3px]"
					/>
					<div class="min-w-0 flex-1">
						{#if showHeading}
							<h1
								class="flex flex-wrap items-center gap-x-2 gap-y-1 text-xl leading-tight font-bold tracking-tight sm:text-2xl"
							>
								<span class="truncate">{modalTitle}</span>
								{#if repoMod.featured}
									<span
										class="badge badge-primary badge-soft badge-xs sm:badge-sm gap-1 font-normal"
										title={m.repo_featured_hint()}
									>
										<Icon icon={StarIcon} size={10} class="fill-current" />
										{m.repo_featured()}
									</span>
								{/if}
								{#if repoMod.meme}
									<span
										class="badge badge-soft badge-xs sm:badge-sm gap-1 font-normal"
									>
										<Icon icon={SmileIcon} size={11} />
										{m.repo_meme()}
									</span>
								{/if}
							</h1>
						{:else}
							<h2
								class="flex flex-wrap items-center gap-x-2 gap-y-1 text-xl leading-tight font-bold tracking-tight"
							>
								<span class="truncate">{modalTitle}</span>
								{#if repoMod.featured}
									<span
										class="badge badge-primary badge-soft badge-xs gap-1 font-normal"
										title={m.repo_featured_hint()}
									>
										<Icon icon={StarIcon} size={10} class="fill-current" />
										{m.repo_featured()}
									</span>
								{/if}
								{#if repoMod.meme}
									<span class="badge badge-soft badge-xs gap-1 font-normal">
										<Icon icon={SmileIcon} size={11} />
										{m.repo_meme()}
									</span>
								{/if}
							</h2>
						{/if}
						<p
							class="text-base-content/80 mt-1 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-xs sm:text-sm"
						>
							<span class="flex items-center gap-1.5">
								{#if repoMod.owner.avatar}
									<img
										src={repoMod.owner.avatar}
										alt=""
										class="size-4 rounded-full"
									/>
								{/if}
								<span>{m.repo_by({ name: repoMod.owner.displayName })}</span>
							</span>
							<span class="text-base-content/40">·</span>
							<span>{kindLabel(repoMod.kind)}</span>
							<span class="text-base-content/40">·</span>
							<span
								class="flex items-center gap-1"
								title={m.repo_downloads({ count: repoMod.downloads })}
							>
								<Icon icon={DownloadIcon} size={12} />
								{formatCount(repoMod.downloads)}
							</span>
						</p>
					</div>

					<!-- Compact InstallCard with attached trust strip -->
					{#if displayVersion}
						<div
							class="rounded-field border-base-300 bg-base-100/85 w-full overflow-hidden border shadow-sm backdrop-blur @lg:w-56 @lg:shrink-0"
						>
							{#if primary}
								{@const what = action(primary)}
								{#if tempestTooOld}
									<div
										class="text-warning flex h-8 items-center justify-center gap-1.5 px-3 text-xs font-semibold"
										title={m.deps_needs_tempest({
											requirement: needsTempest ?? "",
											version: about.data?.appVersion ?? "",
										})}
									>
										<Icon icon={TriangleAlertIcon} size={13} />
										<span class="truncate"
											>{m.repo_needs_newer_tempest({
												requirement: needsTempest ?? "",
											})}</span
										>
									</div>
								{:else if what === "installed"}
									{#if gamePath && installedMod}
										<button
											type="button"
											class="btn btn-ghost btn-sm text-error/90 hover:bg-error/10 hover:text-error w-full rounded-none border-0"
											disabled={isRunning}
											title={isRunning
												? m.repo_close_game_first()
												: `v${primary.version}`}
											onclick={uninstall}
										>
											<Icon icon={TrashIcon} size={13} />
											{m.repo_uninstall()}
										</button>
									{:else}
										<div
											class="text-success flex h-8 items-center justify-center gap-1.5 px-3 text-xs font-semibold"
										>
											<Icon icon={CheckIcon} size={14} />
											{m.repo_installed()} · v{primary.version}
										</div>
									{/if}
								{:else}
									<button
										type="button"
										class="btn btn-primary btn-sm w-full rounded-none border-0"
										disabled={installing !== null}
										title={isRunning
											? m.repo_install_queued_hint()
											: `v${primary.version} · ${fmtSize(primary.size)}`}
										onclick={() => install(primary)}
									>
										{#if installing === primary.version}
											<span class="loading loading-spinner loading-xs"></span>
										{:else}
											<Icon icon={DownloadIcon} size={13} />
										{/if}
										{what === "update"
											? m.repo_update_available({ version: primary.version })
											: `${m.repo_install()} v${primary.version}`}
									</button>
								{/if}
							{:else}
								<div
									class="text-base-content/60 flex h-8 items-center justify-center px-3 text-xs"
								>
									{m.repo_incompatible({ patch: patch ?? "" })}
								</div>
							{/if}
							<div
								class="flex items-center gap-1.5 px-2.5 py-1 text-[11px] {toneStrip[
									trust.tone
								]}"
								title={trust.hint}
							>
								<Icon icon={trust.icon} size={11} class="shrink-0" />
								<span class="truncate font-semibold">{trust.label}</span>
								{#if versions.length > 1}
									<button
										type="button"
										class="ml-auto shrink-0 cursor-pointer pl-1 whitespace-nowrap opacity-80 hover:underline hover:opacity-100"
										onclick={() => (tab = "versions")}
									>
										{m.repo_versions_count({ count: versions.length })}
									</button>
								{:else}
									<span class="ml-auto shrink-0 pl-1 font-mono opacity-75">
										{fmtSize(displayVersion.size)}
									</span>
								{/if}
							</div>
						</div>
					{/if}
				{:else if installedMod}
					{#if localIcon}
						<img
							src={localIcon}
							alt=""
							class="bg-base-300 ring-base-100 size-14 shrink-0 rounded-lg object-cover shadow-sm ring-2"
						/>
					{:else}
						<div
							class="bg-base-300 text-base-content/60 ring-base-100 flex size-14 shrink-0 items-center justify-center rounded-lg shadow-sm ring-2"
						>
							<Icon icon={BoxIcon} size={26} />
						</div>
					{/if}
					<div class="min-w-0 flex-1">
						{#if showHeading}
							<h1
								class="truncate text-xl leading-tight font-bold tracking-tight sm:text-2xl"
							>
								{modalTitle}
							</h1>
						{:else}
							<h2 class="truncate text-xl leading-tight font-bold tracking-tight">
								{modalTitle}
							</h2>
						{/if}
						<p
							class="text-base-content/80 mt-1 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-xs sm:text-sm"
						>
							{#if installedMod.Authors && installedMod.Authors.length > 0}
								<span>
									{m.repo_by({
										name: installedMod.Authors.map((a) => a.Name).join(", "),
									})}
								</span>
							{:else}
								<span
									>{m.repo_by({
										name: installedMod.Author || m.common_unknown(),
									})}</span
								>
							{/if}
						</p>
					</div>
					{#if gamePath}
						<button
							type="button"
							class="btn btn-sm btn-ghost border-base-300 bg-base-100/85 text-error/90 hover:bg-error/10 hover:text-error hover:border-error/30 shrink-0 border backdrop-blur"
							disabled={isRunning || isPendingRemoval}
							title={isRunning
								? m.repo_close_game_first()
								: installedMod.Version
									? `v${installedMod.Version}`
									: undefined}
							onclick={uninstall}
						>
							<Icon icon={TrashIcon} size={14} />
							{m.repo_uninstall()}
						</button>
					{:else}
						<span
							class="rounded-field border-base-300 bg-base-100/85 text-success flex shrink-0 items-center gap-1.5 border px-3 py-1.5 text-xs font-semibold backdrop-blur"
						>
							<Icon icon={CheckIcon} size={14} />
							{m.repo_installed()}{#if installedMod.Version}{` · v${installedMod.Version}`}{/if}
						</span>
					{/if}
				{/if}
			</div>
		</section>

		<!-- AI disclosure band attached directly under the banner -->
		{#if repoMod?.aiDisclosure}
			<details
				class="group bg-base-200 border-base-300 border text-xs {isModal
					? 'border-x-0 border-t-0'
					: 'rounded-b-box border-t-0'}"
			>
				<summary
					class="flex cursor-pointer list-none items-start gap-2.5 px-4 py-1.5 [&::-webkit-details-marker]:hidden"
				>
					<span class="badge badge-primary badge-soft badge-xs mt-0.5 shrink-0 gap-1">
						<Icon icon={SparklesIcon} size={10} />
						{m.repo_uses_ai()}
					</span>
					<span class="text-base-content/80 min-w-0 flex-1">
						<span
							class="line-clamp-1 wrap-anywhere group-open:line-clamp-none group-open:whitespace-pre-line"
							>{repoMod.aiDisclosure}</span
						>
						{#if repoMod.aiDisclosureLocked}
							<span class="text-base-content/60 mt-1 hidden group-open:block"
								>{m.repo_ai_by_moderators()}</span
							>
						{/if}
					</span>
					{#if aiOpens}
						<Icon
							icon={ChevronDownIcon}
							size={14}
							class="text-base-content/60 mt-0.5 shrink-0 group-open:rotate-180"
						/>
					{/if}
				</summary>
			</details>
		{/if}

		<!-- Main content area -->
		<div class="flex flex-col gap-4 {isModal ? 'p-4' : 'mt-4'}">
			{#if deprecation}
				<div role="note" class="alert alert-warning alert-soft py-2 text-sm">
					<Icon icon={TriangleAlertIcon} size={16} />
					<span class="wrap-break-word">{describeDeprecation(deprecation)}</span>
					{#if deprecation.replacement}
						{@const replacement = deprecation.replacement}
						<button
							type="button"
							class="btn btn-sm"
							disabled={switching || (!!installedMod && isRunning)}
							onclick={() => useReplacement(replacement)}
						>
							{#if switching}<span class="loading loading-spinner loading-xs"
								></span>{/if}
							{installedMod
								? m.mod_deprecated_switch({ id: replacement })
								: m.mod_deprecated_view({ id: replacement })}
						</button>
					{/if}
				</div>
			{/if}

			<div
				class="grid grid-cols-1 gap-5 {showSidebar
					? '@2xl:grid-cols-[minmax(0,1fr)_232px]'
					: ''}"
			>
				<!-- Left column: summary, tabs, tab content -->
				<div class="flex min-w-0 flex-col gap-3">
					{#if repoMod?.summary}
						<p class="text-base-content/90 text-base leading-snug">
							{repoMod.summary}
						</p>
					{/if}

					<div role="tablist" class="tabs tabs-border">
						<button
							type="button"
							role="tab"
							class="tab"
							class:tab-active={tab === "readme"}
							onclick={() => (tab = "readme")}>{m.repo_tab_readme()}</button
						>
						{#if repoMod}
							<button
								type="button"
								role="tab"
								class="tab"
								class:tab-active={tab === "versions"}
								onclick={() => (tab = "versions")}
							>
								{m.repo_tab_versions({ count: versions.length })}
							</button>
						{/if}
						{#if installedMod && (installedMod.InstalledFiles?.length ?? 0) > 0}
							<button
								type="button"
								role="tab"
								class="tab"
								class:tab-active={tab === "files"}
								onclick={() => (tab = "files")}
							>
								{m.mod_details_tab_files({
									count: installedMod.InstalledFiles?.length ?? 0,
								})}
							</button>
						{/if}
						{#if deltaPaths.length > 0}
							<button
								type="button"
								role="tab"
								class="tab"
								class:tab-active={tab === "delta-edits"}
								onclick={() => (tab = "delta-edits")}
							>
								{m.mod_details_tab_delta_edits({ count: deltaPaths.length })}
							</button>
						{/if}
						{#if luaPaths.length > 0}
							<button
								type="button"
								role="tab"
								class="tab"
								class:tab-active={tab === "lua-scripts"}
								onclick={() => (tab = "lua-scripts")}
							>
								{m.mod_details_tab_lua_scripts({ count: luaPaths.length })}
							</button>
						{/if}
					</div>

					{#if tab === "delta-edits" && deltaPaths.length > 0 && gamePath}
						<div class="min-h-0 flex-1 overflow-hidden">
							<ModFileTree
								files={deltaPaths}
								basePath={gamePath}
								modId={installedMod?.Id}
								storePath={installedMod?.StorePath}
								ownedFiles={deltaPaths}
							/>
						</div>
					{:else if tab === "lua-scripts" && installedMod && gamePath}
						<div class="min-h-0 flex-1 overflow-hidden">
							<ModFileTree
								files={luaPaths}
								basePath={gamePath}
								displayBasePath={luaRoot}
								modId={installedMod.Id}
								storePath={installedMod.StorePath}
								ownedFiles={luaPaths}
							/>
						</div>
					{:else if tab === "files" && installedMod && gamePath}
						<ModFileTree
							files={installedMod.InstalledFiles}
							basePath={gamePath}
							modId={installedMod.Id}
							storePath={installedMod.StorePath}
							ownedFiles={installedMod.OwnedFiles}
						/>
					{:else if tab === "readme"}
						{#if repoMod}
							{#if screenshots.length > 0}
								{@const activeIdx = Math.min(shotIndex, screenshots.length - 1)}
								{@const shot = screenshots[activeIdx]!}
								<figure class="group/carousel flex flex-col gap-2">
									<div
										class="bg-base-300 rounded-box relative aspect-video w-full overflow-hidden"
									>
										<button
											type="button"
											class="absolute inset-0 block h-full w-full cursor-zoom-in"
											aria-label={shot.caption || `Preview ${activeIdx + 1}`}
											onclick={() => (lightboxOpen = true)}
										>
											{#key shot.url}
												<img
													src={shot.url}
													alt={shot.caption ?? ""}
													class="h-full w-full object-contain"
												/>
											{/key}
										</button>
										{#if screenshots.length > 1}
											<button
												type="button"
												class="btn btn-circle btn-xs bg-base-100/85 absolute top-1/2 left-2 -translate-y-1/2 border-0 opacity-0 backdrop-blur transition-opacity group-hover/carousel:opacity-100 focus-visible:opacity-100"
												aria-label={m.repo_previous_preview()}
												onclick={() => stepShot(-1)}
											>
												<Icon icon={ChevronLeftIcon} size={14} />
											</button>
											<button
												type="button"
												class="btn btn-circle btn-xs bg-base-100/85 absolute top-1/2 right-2 -translate-y-1/2 border-0 opacity-0 backdrop-blur transition-opacity group-hover/carousel:opacity-100 focus-visible:opacity-100"
												aria-label={m.repo_next_preview()}
												onclick={() => stepShot(1)}
											>
												<Icon icon={ChevronRightIcon} size={14} />
											</button>
										{/if}
										{#if shot.caption || screenshots.length > 1}
											<span
												class="bg-base-100/85 absolute bottom-2 left-2 max-w-[70%] truncate rounded px-2 py-0.5 text-xs font-medium backdrop-blur"
												title={shot.caption || undefined}
											>
												{screenshots.length > 1
													? `${activeIdx + 1}/${screenshots.length}`
													: ""}{screenshots.length > 1 && shot.caption
													? " · "
													: ""}{shot.caption ?? ""}
											</span>
										{/if}
									</div>
									{#if screenshots.length > 1}
										<div class="flex gap-1.5 overflow-x-auto pb-0.5">
											{#each screenshots as s, i (s.url)}
												<button
													type="button"
													class="rounded-field aspect-video w-20 shrink-0 cursor-pointer overflow-hidden border-2 transition-opacity {i ===
													activeIdx
														? 'border-primary opacity-100'
														: 'border-transparent opacity-60 hover:opacity-100'}"
													aria-label={s.caption || `${i + 1}`}
													aria-current={i === activeIdx
														? "true"
														: undefined}
													onclick={() => (shotIndex = i)}
												>
													<img
														src={s.thumbUrl ?? s.url}
														alt=""
														class="h-full w-full object-cover"
													/>
												</button>
											{/each}
										</div>
									{/if}
								</figure>
							{/if}
							{#if modQuery.isPlaceholderData}
								<div class="flex h-24 items-center justify-center">
									<span class="loading loading-spinner loading-md opacity-30"
									></span>
								</div>
							{:else if readmeHtml}
								<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
								<article class="prose prose-sm max-w-none" onclick={openProseLink}>
									{@html readmeHtml}
								</article>
							{:else}
								<p class="text-base-content/50 py-6 text-center text-sm italic">
									{m.mod_details_no_readme()}
								</p>
							{/if}
						{:else if installedMod?.ReadmeContent}
							{#if isLocalReadmeMarkdown}
								<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
								<article class="prose prose-sm max-w-none" onclick={openProseLink}>
									{@html localReadmeHtml}
								</article>
							{:else}
								<pre
									class="bg-base-200 border-base-300 rounded-box border p-3 font-mono text-xs whitespace-pre-wrap">{installedMod.ReadmeContent}</pre>
							{/if}
						{:else}
							<p class="text-base-content/50 py-8 text-center text-sm italic">
								{m.mod_details_no_readme()}
							</p>
						{/if}
					{:else if versionsQuery.isPending}
						<div class="flex h-24 items-center justify-center">
							<span class="loading loading-spinner loading-md opacity-30"></span>
						</div>
					{:else}
						<ul
							class="border-base-300 rounded-box divide-base-300 divide-y overflow-hidden border"
						>
							{#each versions as v, i (v.id)}
								{@const ok = isCompatible(v.compat, patch)}
								{@const what = action(v)}
								{@const compat = describeCompat(v.compat)}
								<li
									class="flex items-start gap-3 px-3.5 py-2.5"
									class:bg-base-200={what === "installed"}
								>
									<div class="min-w-0 flex-1">
										<div
											class="flex flex-wrap items-baseline gap-x-2 gap-y-0.5"
										>
											<span
												class="font-mono text-sm font-semibold"
												class:opacity-50={!ok}>v{v.version}</span
											>
											{#if i === 0}
												<span class="badge badge-primary badge-xs"
													>{m.repo_latest()}</span
												>
											{/if}
											<span class="text-base-content/50 text-xs">
												{#if v.publishedAt}{new Date(
														v.publishedAt,
													).toLocaleDateString()} ·{/if}
												{compat === "all"
													? m.repo_any_patch()
													: m.repo_patch({ patch: compat || "–" })} · {fmtSize(
													v.size,
												)}
											</span>
										</div>
										{#if v.changelog}
											<p
												class="text-base-content/70 mt-1 text-xs whitespace-pre-line"
											>
												{v.changelog}
											</p>
										{/if}
									</div>
									<div class="flex shrink-0 items-center pt-0.5">
										{#if what === "installed"}
											<span
												class="text-success flex items-center gap-1 text-xs font-medium"
											>
												<Icon icon={CheckIcon} size={13} />
												{m.repo_installed()}
											</span>
										{:else if !ok}
											<span class="text-base-content/50 text-xs">
												{m.repo_incompatible({ patch: patch ?? "" })}
											</span>
										{:else}
											<button
												type="button"
												class="btn btn-xs {what === 'downgrade'
													? ''
													: 'btn-primary'}"
												disabled={installing !== null}
												title={isRunning
													? m.repo_install_queued_hint()
													: undefined}
												onclick={() => install(v)}
											>
												{#if installing === v.version}
													<span class="loading loading-spinner loading-xs"
													></span>
												{:else}
													<Icon icon={DownloadIcon} size={12} />
												{/if}
												{what === "update"
													? m.repo_update()
													: what === "downgrade"
														? m.repo_downgrade()
														: m.repo_install()}
											</button>
										{/if}
									</div>
								</li>
							{:else}
								<li class="text-base-content/60 px-3.5 py-3 text-sm">
									{m.repo_no_published_version()}
								</li>
							{/each}
						</ul>
					{/if}
				</div>

				<!-- Right sidebar: ModFacts, compact VersionList timeline, Authors & Tags -->
				{#if showSidebar}
					<aside class="flex flex-col gap-3">
						<!-- Facts card -->
						<div
							class="bg-base-200 border-base-300 rounded-box flex flex-col gap-3 border p-3 text-xs"
						>
							<dl class="grid grid-cols-2 gap-2.5">
								<div>
									<dt class="text-base-content/60">{m.common_version()}</dt>
									<dd class="font-mono font-semibold">
										{#if displayVersion}v{displayVersion.version}{:else if installedMod?.Version}v{installedMod.Version}{:else}–{/if}
									</dd>
								</div>
								{#if repoMod}
									<div>
										<dt class="text-base-content/60">
											{m.repo_fact_works_on()}
										</dt>
										<dd class="truncate font-semibold" title={displayCompat}>
											{displayCompat}
										</dd>
									</div>
									<div>
										<dt class="text-base-content/60">
											{m.repo_fact_installs()}
										</dt>
										<dd class="flex items-center gap-1 font-semibold">
											<Icon icon={DownloadIcon} size={11} />
											{formatCount(repoMod.downloads)}
										</dd>
									</div>
									<div>
										<dt class="text-base-content/60">
											{m.repo_fact_updated()}
										</dt>
										<dd
											class="flex items-center gap-1 font-semibold"
											title={formatDateTime(repoMod.updatedAt)}
										>
											<Icon icon={ClockIcon} size={11} />
											{relativeDate(repoMod.updatedAt)}
										</dd>
									</div>
								{/if}
								{#if sideText}
									<div>
										<dt class="text-base-content/60">
											{m.repo_fact_runs_on()}
										</dt>
										<dd class="font-semibold">{sideText}</dd>
									</div>
								{/if}
								{#if !repoMod && installedMod}
									<div>
										<dt class="text-base-content/60">
											{m.mod_details_format_kind()}
										</dt>
										<dd class="font-semibold">
											{installedMod.Kind}
										</dd>
									</div>
								{/if}
							</dl>

							{#if requires.length > 0 || needsTempest !== undefined}
								<div class="border-base-300 border-t pt-2.5">
									<p class="text-base-content/60 mb-1.5">{m.repo_requires()}</p>
									<ul class="flex flex-col gap-1">
										{#if needsTempest !== undefined}
											<li class="flex items-center justify-between gap-2">
												<span class="font-semibold">Tempest</span>
												<span class="text-base-content/60 font-mono">
													{describeRequirement(needsTempest)}
												</span>
											</li>
										{/if}
										{#each requires as dep (dep.id)}
											<li class="flex items-center justify-between gap-2">
												<span class="truncate font-mono">{dep.id}</span>
												<span
													class="text-base-content/60 shrink-0 font-mono"
												>
													{describeRequirement(dep.requirement)}
												</span>
											</li>
										{/each}
									</ul>
								</div>
							{/if}

							{#if incompatible.length > 0}
								<div class="border-base-300 border-t pt-2.5">
									<p class="text-base-content/60 mb-1.5">
										{m.repo_incompatible_with()}
									</p>
									<ul class="flex flex-col gap-1">
										{#each incompatible as other (other.id)}
											<li class="flex items-center justify-between gap-2">
												<span class="truncate font-mono">{other.id}</span>
												<span
													class="text-base-content/60 shrink-0 font-mono"
												>
													{other.requirement}
												</span>
											</li>
										{/each}
									</ul>
								</div>
							{/if}

							{#if repoMod}
								<details class="border-base-300 border-t pt-2.5">
									<summary
										class="text-base-content/60 hover:text-base-content cursor-pointer font-semibold"
									>
										{m.repo_technical_details()}
									</summary>
									<dl class="mt-2 grid grid-cols-[auto_1fr] gap-x-2.5 gap-y-1.5">
										<dt class="text-base-content/60">ID</dt>
										<dd class="font-mono break-all">{repoMod.id}</dd>
										{#if displayVersion?.signer}
											<dt class="text-base-content/60">Key</dt>
											<dd class="font-mono text-[10px] break-all">
												{displayVersion.signer.fingerprint}
											</dd>
										{/if}
										{#if displayVersion?.sha256}
											<dt class="text-base-content/60">SHA-256</dt>
											<dd class="font-mono text-[10px] break-all">
												{displayVersion.sha256}
											</dd>
										{/if}
									</dl>
								</details>

								<div class="border-base-300 flex flex-wrap gap-1 border-t pt-2">
									<button
										type="button"
										class="btn btn-ghost btn-xs flex-1"
										onclick={() => (bugOpen = true)}
									>
										<Icon icon={LifeBuoy} size={12} />
										{m.repo_bug_get_help()}
									</button>
									<button
										type="button"
										class="btn btn-ghost btn-xs flex-1"
										onclick={() => openUrl(repoMod.url)}
									>
										<Icon icon={ExternalLinkIcon} size={12} />
										{m.repo_open_in_browser()}
									</button>
								</div>
							{/if}
						</div>

						<!-- Compact Versions timeline matching VersionList.astro -->
						{#if repoMod && versions.length > 0}
							{@const solo = timelineVersions.length === 1}
							<section
								class="bg-base-200 border-base-300 rounded-box border p-3 text-xs"
							>
								<h3 class="mb-2 text-sm font-semibold">
									{m.repo_versions()}
									<span class="text-base-content/60 font-normal">
										({versions.length})
									</span>
								</h3>
								<ol class="flex flex-col gap-0.5 {solo ? '' : 'ml-1.5'}">
									{#each timelineVersions as v, idx (v.id)}
										{@const isLatest = idx === 0}
										{@const isOldest = idx === timelineVersions.length - 1}
										{@const isCurrent = action(v) === "installed"}
										{@const at = isLatest
											? "top-1/3"
											: isOldest
												? "top-2/3"
												: "top-1/2"}
										<li class="relative {solo ? '' : 'pl-3.5'}">
											{#if !isLatest}
												<span
													class="bg-base-300 absolute -top-0.5 -left-px w-0.5 {isOldest
														? 'bottom-1/3'
														: 'bottom-1/2'}"
													aria-hidden="true"
												></span>
											{/if}
											{#if !isOldest}
												<span
													class="bg-base-300 absolute -bottom-0.5 -left-px w-0.5 {at}"
													aria-hidden="true"
												></span>
											{/if}
											{#if !solo}
												<span
													class="absolute -left-[5px] size-2.5 -translate-y-1/2 rounded-full border-2 {at} {isCurrent
														? 'bg-primary border-primary'
														: isLatest
															? 'border-primary bg-base-200'
															: 'border-base-content/30 bg-base-200'}"
													aria-hidden="true"
												></span>
											{/if}
											<button
												type="button"
												class="rounded-field block w-full cursor-pointer px-2 py-1 text-left transition-colors {isCurrent
													? 'bg-primary/10'
													: 'hover:bg-base-300/60'}"
												onclick={() => (tab = "versions")}
											>
												<span class="flex items-center gap-1.5">
													<span class="font-mono font-semibold"
														>v{v.version}</span
													>
													{#if isLatest}
														<span class="badge badge-primary badge-xs"
															>{m.repo_latest()}</span
														>
													{/if}
													{#if v.publishedAt}
														<span
															class="text-base-content/55 ml-auto text-[10px]"
														>
															{new Date(
																v.publishedAt,
															).toLocaleDateString()}
														</span>
													{/if}
												</span>
												<span
													class="text-base-content/60 block text-[11px]"
												>
													{fmtSize(v.size)}
												</span>
											</button>
										</li>
									{/each}
								</ol>
								{#if olderVersionCount > 0}
									<button
										type="button"
										class="link mt-2 cursor-pointer text-xs no-underline hover:underline"
										onclick={() => (tab = "versions")}
									>
										{m.repo_show_older({ count: olderVersionCount })}
									</button>
								{/if}
							</section>
						{/if}

						<!-- Tags / Authors card -->
						{#if (repoMod && repoMod.tags.length > 0) || (installedMod?.Authors && installedMod.Authors.length > 0)}
							<section
								class="bg-base-200 border-base-300 rounded-box flex flex-col gap-2 border p-3 text-xs"
							>
								{#if installedMod?.Authors && installedMod.Authors.length > 0}
									<h3 class="font-semibold">{m.mod_details_authors()}</h3>
									<ul class="flex flex-col gap-1">
										{#each installedMod.Authors as author (author.Link || author.Name)}
											<li>
												{#if author.Link}
													<button
														type="button"
														class="link inline-flex cursor-pointer items-center gap-1"
														onclick={() => void openUrl(author.Link)}
													>
														{author.Name}
														<Icon icon={ExternalLinkIcon} size={10} />
													</button>
												{:else}
													{author.Name}
												{/if}
											</li>
										{/each}
									</ul>
								{/if}
								{#if repoMod && repoMod.tags.length > 0}
									<div class="flex flex-wrap gap-1">
										{#each repoMod.tags as tag (tag)}
											{#if onFilterTag}
												<button
													type="button"
													class="badge badge-ghost badge-sm hover:badge-primary cursor-pointer"
													onclick={() => onFilterTag(tag)}
												>
													#{tag}
												</button>
											{:else}
												<span class="badge badge-ghost badge-sm"
													>#{tag}</span
												>
											{/if}
										{/each}
									</div>
								{/if}
							</section>
						{/if}
					</aside>
				{/if}
			</div>
		</div>
	</div>
{/if}

{#if repoMod && modId}
	<BugReportModal
		bind:open={bugOpen}
		{modId}
		versions={versions.map((v) => v.version)}
		defaultVersion={installedVersion ?? ""}
		defaultGameVersion={patch ?? ""}
	/>
{/if}

<svelte:window onkeydowncapture={handleLightboxKey} />

{#if lightboxOpen && screenshots.length > 0}
	{@const activeIdx = Math.min(shotIndex, screenshots.length - 1)}
	{@const shot = screenshots[activeIdx]!}
	<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
	<div
		role="dialog"
		aria-modal="true"
		aria-label={`${modalTitle} previews`}
		tabindex="-1"
		class="fixed inset-0 z-100 flex items-center justify-center bg-black/90 text-white"
		onclick={(e) => {
			if (e.target === e.currentTarget) lightboxOpen = false;
		}}
	>
		<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
		<div
			class="flex h-full w-full items-center justify-center px-4 pt-16 pb-24 sm:px-20"
			onclick={(e) => {
				if (e.target === e.currentTarget) lightboxOpen = false;
			}}
		>
			{#key shot.url}
				<img
					src={shot.url}
					width={shot.width}
					height={shot.height}
					alt={shot.caption
						? `${modalTitle}: ${shot.caption}`
						: `${modalTitle} screenshot ${activeIdx + 1}`}
					class="h-auto max-h-full w-auto max-w-full object-contain select-none"
				/>
			{/key}
		</div>

		<div class="fixed top-4 right-4 flex gap-2">
			<button
				type="button"
				class="btn btn-circle btn-sm btn-ghost text-white hover:bg-white/15"
				aria-label="Open the original image"
				title="Open the original image"
				onclick={() => void openUrl(shot.url)}
			>
				<Icon icon={ExternalLinkIcon} size={16} />
			</button>
			<button
				type="button"
				class="btn btn-circle btn-sm btn-ghost text-white hover:bg-white/15"
				aria-label="Close"
				onclick={() => (lightboxOpen = false)}
			>
				<Icon icon={Cancel01Icon} size={18} />
			</button>
		</div>

		{#if screenshots.length > 1}
			<button
				type="button"
				class="btn btn-circle btn-ghost fixed top-1/2 left-2 -translate-y-1/2 text-white hover:bg-white/15 sm:left-4"
				aria-label={m.repo_previous_preview()}
				onclick={() => stepShot(-1)}
			>
				<Icon icon={ChevronLeftIcon} size={28} />
			</button>
			<button
				type="button"
				class="btn btn-circle btn-ghost fixed top-1/2 right-2 -translate-y-1/2 text-white hover:bg-white/15 sm:right-4"
				aria-label={m.repo_next_preview()}
				onclick={() => stepShot(1)}
			>
				<Icon icon={ChevronRightIcon} size={28} />
			</button>
		{/if}

		<div class="fixed inset-x-0 bottom-4 flex flex-col items-center gap-2.5 px-4">
			{#if shot.caption}
				<p class="max-w-2xl text-center text-sm text-white/85">{shot.caption}</p>
			{/if}
			{#if screenshots.length > 1}
				<div class="flex items-center gap-1.5">
					{#each screenshots as s, i (s.url)}
						<button
							type="button"
							class="h-2 cursor-pointer rounded-full transition-all {i === activeIdx
								? 'w-5 bg-white'
								: 'w-2 bg-white/40 hover:bg-white/70'}"
							aria-label={s.caption || `${i + 1}`}
							aria-current={i === activeIdx ? "true" : undefined}
							onclick={() => (shotIndex = i)}
						></button>
					{/each}
				</div>
			{/if}
		</div>
	</div>
{/if}
