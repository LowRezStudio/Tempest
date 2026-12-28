<script lang="ts">
	import {
		Check,
		ChevronDown,
		Download,
		ExternalLink,
		LifeBuoy,
		Sparkles,
		Star,
		TriangleAlert,
	} from "@lucide/svelte";
	import ModFileTree from "$lib/components/mods/ModFileTree.svelte";
	import Modal from "$lib/components/ui/Modal.svelte";
	import { kindLabel } from "$lib/mods/listing";
	import { deprecationOf, describeDeprecation, switchToReplacement } from "$lib/mods/replacement";
	import { installFromRepo } from "$lib/mods/repoInstall";
	import { holdModVersion } from "$lib/mods/updates.svelte";
	import { m } from "$lib/paraglide/messages";
	import { openUrl } from "$lib/platform/api";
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
	import RepoTrustBadge from "./RepoTrustBadge.svelte";
	import type { ModRecord } from "$lib/core/mods";
	import type { RepoVersion } from "$lib/queries/repo";

	interface Props {
		open?: boolean;
		modId: string | null;
		gamePath: string;
		patch: string | undefined;
		installedVersion?: string;
		isRunning: boolean;
		installedMod?: ModRecord;
		/** Set by whoever opens it, e.g. straight to the versions from a mod's version */
		tab?: "readme" | "versions" | "files" | "delta-edits" | "lua-scripts";
	}

	let {
		open = $bindable(false),
		modId = $bindable(),
		gamePath,
		patch,
		installedVersion,
		isRunning,
		installedMod,
		tab = $bindable("readme"),
	}: Props = $props();

	const modQuery = createRepoModQuery(
		() => modId,
		() => open,
	);
	const versionsQuery = createRepoVersionsQuery(
		() => modId,
		() => open,
	);

	let installing = $state<string | null>(null);
	let bugOpen = $state(false);

	const readmeHtml = $derived(
		modQuery.data?.readme ? renderUntrustedMarkdown(modQuery.data.readme) : "",
	);
	const versions = $derived((versionsQuery.data ?? []).filter((v) => v.status === "approved"));
	// The newest version for this patch: what the Overview offers to install.
	const primaryVersion = $derived(
		versions.find((v) => isCompatible(v.compat, patch)) ??
			(versionsQuery.isPending &&
			modQuery.data?.latest &&
			isCompatible(modQuery.data.latest.compat, patch)
				? modQuery.data.latest
				: null),
	);
	const screenshots = $derived(modQuery.data?.latest?.assets?.screenshots ?? []);
	const deltaPaths = $derived(
		(installedMod?.DeltaFiles ?? []).map((file) => {
			const normalized = file.replaceAll("\\", "/");
			const base = gamePath.replaceAll("\\", "/").replace(/\/$/, "");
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
	// What the offered version needs: other mods (installed alongside) and a launcher version.
	const about = createAboutInfoQuery();
	const requires = $derived(modDependencies(primaryVersion?.dependencies ?? []));
	const needsTempest = $derived(
		primaryVersion ? tempestRequirement(primaryVersion.dependencies ?? []) : undefined,
	);
	const tempestTooOld = $derived(
		needsTempest !== undefined &&
			!!about.data?.appVersion &&
			!satisfies(about.data.appVersion, needsTempest),
	);
	const incompatible = $derived(primaryVersion?.incompatible ?? []);
	const deprecation = $derived(deprecationOf(installedMod, modQuery.data ?? undefined));
	// Whether the AI band has more to show than its one line.
	const aiOpens = $derived.by(() => {
		const text = modQuery.data?.aiDisclosure ?? "";
		return text.length > 60 || text.includes("\n") || !!modQuery.data?.aiDisclosureLocked;
	});
	let switching = $state(false);

	async function useReplacement(replacement: string) {
		if (switching) return;
		if (!installedMod) {
			modId = replacement;
			return;
		}
		switching = true;
		try {
			await switchToReplacement(gamePath, installedMod, replacement);
		} finally {
			switching = false;
		}
	}
	let shotIndex = $state(0);
	$effect(() => {
		void modId;
		shotIndex = 0;
	});

	function action(v: RepoVersion): "installed" | "update" | "downgrade" | "install" {
		if (!installedVersion) return "install";
		const d = compareVersions(v.version, installedVersion);
		return d === 0 ? "installed" : d > 0 ? "update" : "downgrade";
	}

	async function install(v: RepoVersion) {
		if (installing || !modId) return;
		installing = v.version;
		try {
			const going = action(v) === "downgrade";
			const outcome = await installFromRepo(
				gamePath,
				modId,
				v.version,
				modQuery.data?.name ?? modId,
				{ replace: !!installedVersion },
			);
			if (going && (outcome.status === "installed" || outcome.status === "queued")) {
				holdModVersion(gamePath, modId, v.version);
			}
		} finally {
			installing = null;
		}
	}

	const fmtSize = (n: number) =>
		n < 1024 ** 2 ? `${(n / 1024).toFixed(0)} KB` : `${(n / 1024 ** 2).toFixed(1)} MB`;
</script>

<Modal
	bind:open
	title={modQuery.data?.name ?? modId ?? ""}
	class="h-[85vh] max-w-3xl scrollbar-gutter-stable"
>
	{#if modQuery.isPending}
		<div class="flex h-40 items-center justify-center">
			<span class="loading loading-spinner loading-lg opacity-30"></span>
		</div>
	{:else if modQuery.isError || !modQuery.data}
		<p class="text-error text-sm">{m.repo_unreachable()}</p>
	{:else}
		{@const mod = modQuery.data}
		{@const primary = primaryVersion}
		<div class="flex flex-col gap-4">
			<div class="flex items-start gap-3">
				<RepoModIcon {mod} size={48} />
				<div class="flex min-w-0 flex-1 flex-col gap-1.5">
					<p class="text-base-content/80 text-sm">{mod.summary}</p>
					<div class="flex flex-wrap items-center gap-1.5 text-sm">
						<span class="text-base-content/70 mr-1 flex items-center gap-1.5">
							{#if mod.owner.avatar}
								<img src={mod.owner.avatar} alt="" class="size-4 rounded-full" />
							{/if}
							{mod.owner.displayName}
						</span>
						{#if mod.featured}
							<span
								class="badge badge-warning badge-soft badge-sm gap-1"
								title={m.repo_featured_hint()}
							>
								<Star size={11} class="fill-current" />
								{m.repo_featured()}
							</span>
						{/if}
						<RepoTrustBadge latest={mod.latest} />
						<span class="badge badge-ghost badge-sm">{kindLabel(mod.kind)}</span>
						{#if mod.latest?.side === "server"}
							<span
								class="badge badge-ghost badge-sm"
								title={m.repo_side_server_hint()}>{m.repo_side_server()}</span
							>
						{/if}
						{#each mod.tags as tag (tag)}<span class="badge badge-ghost badge-sm"
								>#{tag}</span
							>{/each}
					</div>
				</div>
				{#if primary}
					{@const what = action(primary)}
					{#if tempestTooOld}
						<span
							class="badge badge-warning shrink-0"
							title={m.deps_needs_tempest({
								requirement: needsTempest ?? "",
								version: about.data?.appVersion ?? "",
							})}
							>{m.repo_needs_newer_tempest({ requirement: needsTempest ?? "" })}</span
						>
					{:else if what === "installed"}
						<span
							class="text-success flex shrink-0 items-center gap-1.5 text-sm font-semibold"
						>
							<Check size={16} />
							{m.repo_installed()}
						</span>
					{:else}
						<button
							class="btn btn-primary btn-sm shrink-0"
							disabled={installing !== null}
							title={isRunning ? m.repo_install_queued_hint() : `v${primary.version}`}
							onclick={() => install(primary)}
						>
							{#if installing === primary.version}<span
									class="loading loading-spinner loading-xs"
								></span>{:else}<Download size={14} />{/if}
							{what === "update"
								? m.repo_update_available({ version: primary.version })
								: m.repo_install()}
						</button>
					{/if}
				{/if}
			</div>
			{#if mod.aiDisclosure}
				<!-- One line under the header; the rest opens in place. -->
				<details class="group bg-base-200 border-base-300 rounded-box border text-sm">
					<summary
						class="flex cursor-pointer list-none items-start gap-3 px-3 py-2 [&::-webkit-details-marker]:hidden"
					>
						<span class="badge badge-primary badge-soft badge-sm shrink-0 gap-1">
							<Sparkles size={12} />
							{m.repo_uses_ai()}
						</span>
						<span class="text-base-content/80 min-w-0 flex-1">
							<span
								class="line-clamp-1 wrap-anywhere group-open:line-clamp-none group-open:whitespace-pre-line"
								>{mod.aiDisclosure}</span
							>
							{#if mod.aiDisclosureLocked}
								<span
									class="text-base-content/60 mt-1 hidden text-xs group-open:block"
									>{m.repo_ai_by_moderators()}</span
								>
							{/if}
						</span>
						{#if aiOpens}
							<ChevronDown
								size={16}
								class="text-base-content/60 mt-0.5 shrink-0 group-open:rotate-180"
							/>
						{/if}
					</summary>
				</details>
			{/if}
			{#if deprecation}
				<div class="alert alert-warning alert-soft py-2 text-sm">
					<TriangleAlert size={16} />
					<span class="wrap-break-word">{describeDeprecation(deprecation)}</span>
					{#if deprecation.replacement}
						{@const replacement = deprecation.replacement}
						<button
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
			{#if requires.length > 0 || needsTempest !== undefined}
				<p class="text-base-content/70 flex flex-wrap items-center gap-1.5 text-xs">
					<span class="font-semibold">{m.repo_requires()}</span>
					{#if needsTempest !== undefined}
						<span class="badge badge-ghost badge-sm font-mono"
							>{m.repo_requires_tempest({
								requirement: describeRequirement(needsTempest),
							})}</span
						>
					{/if}
					{#each requires as dep (dep.id)}
						<span class="badge badge-ghost badge-sm font-mono"
							>{dep.id} {describeRequirement(dep.requirement)}</span
						>
					{/each}
				</p>
			{/if}
			{#if incompatible.length > 0}
				<p class="text-base-content/70 flex flex-wrap items-center gap-1.5 text-xs">
					<span class="font-semibold">{m.repo_incompatible_with()}</span>
					{#each incompatible as other (other.id)}
						<span class="badge badge-ghost badge-sm font-mono"
							>{other.id} {other.requirement}</span
						>
					{/each}
				</p>
			{/if}
			<div class="flex items-center gap-1">
				<button class="btn btn-ghost btn-xs" onclick={() => (bugOpen = true)}>
					<LifeBuoy size={12} />
					{m.repo_bug_get_help()}
				</button>
				<button class="btn btn-ghost btn-xs" onclick={() => openUrl(mod.url)}>
					<ExternalLink size={12} />
					{m.repo_open_in_browser()}
				</button>
			</div>

			<div role="tablist" class="tabs tabs-border">
				<button
					role="tab"
					class="tab"
					class:tab-active={tab === "readme"}
					onclick={() => (tab = "readme")}>{m.repo_tab_readme()}</button
				>
				<button
					role="tab"
					class="tab"
					class:tab-active={tab === "versions"}
					onclick={() => (tab = "versions")}
				>
					{m.repo_tab_versions({ count: versions.length })}
				</button>
				{#if installedMod && (installedMod.InstalledFiles?.length ?? 0) > 0}
					<button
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
						role="tab"
						class="tab"
						class:tab-active={tab === "lua-scripts"}
						onclick={() => (tab = "lua-scripts")}
					>
						{m.mod_details_tab_lua_scripts({ count: luaPaths.length })}
					</button>
				{/if}
			</div>

			{#if tab === "delta-edits" && deltaPaths.length > 0}
				<div class="min-h-0 flex-1 overflow-hidden">
					<ModFileTree
						files={deltaPaths}
						basePath={gamePath}
						modId={installedMod?.Id}
						ownedFiles={deltaPaths}
					/>
				</div>
			{:else if tab === "lua-scripts" && installedMod}
				<div class="min-h-0 flex-1 overflow-hidden">
					<ModFileTree
						files={luaPaths}
						basePath={gamePath}
						displayBasePath={luaRoot}
						modId={installedMod.Id}
						ownedFiles={luaPaths}
					/>
				</div>
			{:else if tab === "files" && installedMod}
				<ModFileTree
					files={installedMod.InstalledFiles}
					basePath={gamePath}
					modId={installedMod.Id}
					ownedFiles={installedMod.OwnedFiles}
				/>
			{:else if tab === "readme"}
				{#if screenshots.length > 0}
					{@const shot = screenshots[Math.min(shotIndex, screenshots.length - 1)]!}
					<figure class="flex flex-col gap-2">
						<div
							class="bg-base-300 rounded-box relative aspect-video w-full overflow-hidden"
						>
							<!-- Keyed, so the previous picture never sits under the new caption while loading. -->
							{#key shot.url}
								<img
									src={shot.url}
									alt={shot.caption ?? ""}
									class="absolute inset-0 h-full w-full object-contain"
								/>
							{/key}
						</div>
						{#if shot.caption}
							<figcaption class="text-base-content/60 text-xs">
								{shot.caption}
							</figcaption>
						{/if}
						{#if screenshots.length > 1}
							<div class="flex gap-2 overflow-x-auto pb-1">
								{#each screenshots as s, i (s.url)}
									<button
										class="rounded-field aspect-video w-24 shrink-0 cursor-pointer overflow-hidden border-2 transition-opacity {i ===
										shotIndex
											? 'border-primary'
											: 'border-transparent opacity-60 hover:opacity-100'}"
										aria-label={s.caption || `${i + 1}`}
										aria-current={i === shotIndex ? "true" : undefined}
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
						<span class="loading loading-spinner loading-md opacity-30"></span>
					</div>
				{:else}
					<article class="prose prose-sm max-w-none">{@html readmeHtml}</article>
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
							class="flex items-start gap-4 px-4 py-3"
							class:bg-base-200={what === "installed"}
						>
							<div class="min-w-0 flex-1">
								<div class="flex flex-wrap items-baseline gap-x-2 gap-y-0.5">
									<span class="font-mono font-semibold" class:opacity-50={!ok}
										>v{v.version}</span
									>
									{#if i === 0}
										<span
											class="border-base-content/15 text-base-content/60 rounded border px-1 text-[10px] font-semibold tracking-wide uppercase"
										>
											{m.repo_latest()}
										</span>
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
										class="text-base-content/70 mt-1 text-sm whitespace-pre-line"
									>
										{v.changelog}
									</p>
								{/if}
							</div>
							<div class="flex shrink-0 items-center pt-0.5">
								{#if what === "installed"}
									<span
										class="text-base-content/70 flex items-center gap-1 text-xs"
									>
										<Check size={14} />
										{m.repo_installed()}
									</span>
								{:else if !ok}
									<span class="text-base-content/50 text-xs">
										{m.repo_incompatible({ patch: patch ?? "" })}
									</span>
								{:else}
									<button
										class="btn btn-sm {what === 'downgrade'
											? ''
											: 'btn-primary'}"
										disabled={installing !== null}
										title={isRunning ? m.repo_install_queued_hint() : undefined}
										onclick={() => install(v)}
									>
										{#if installing === v.version}
											<span class="loading loading-spinner loading-xs"></span>
										{:else}
											<Download size={14} />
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
						<li class="text-base-content/60 px-4 py-3 text-sm">
							{m.repo_no_published_version()}
						</li>
					{/each}
				</ul>
			{/if}
		</div>
	{/if}
</Modal>

<BugReportModal
	bind:open={bugOpen}
	{modId}
	versions={versions.map((v) => v.version)}
	defaultVersion={installedVersion ?? ""}
	defaultGameVersion={patch ?? ""}
/>
