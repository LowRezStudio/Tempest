<script lang="ts">
	import {
		ArrowLeft01Icon,
		ArrowRight01Icon,
		ChevronDownIcon,
		DownloadIcon,
		ExternalLinkIcon,
		LifeBuoy,
		RefreshCwIcon,
		SearchXIcon,
		SmileIcon,
		SparklesIcon,
		StarIcon,
		TriangleAlertIcon,
	} from "@hugeicons/core-free-icons";
	import Icon from "$lib/components/ui/Icon.svelte";
	import {
		formatCount,
		formatDateTime,
		kindHint,
		kindLabel,
		relativeDate,
	} from "$lib/mods/listing";
	import { deprecationOf, describeDeprecation } from "$lib/mods/replacement";
	import {
		hasExpandableAiDisclosure,
		openProseLink,
		selectPrimaryVersion,
	} from "$lib/mods/repoDetails";
	import { installFromRepo } from "$lib/mods/repoInstall";
	import { pickCompatibleInstance } from "$lib/mods/ui.svelte";
	import { m } from "$lib/paraglide/messages";
	import { openUrl } from "$lib/platform/api";
	import { createAboutInfoQuery } from "$lib/queries/about";
	import { createRepoModQuery, createRepoVersionsQuery } from "$lib/queries/repo";
	import { formatBytes } from "$lib/rigby/format";
	import {
		describeRequirement,
		modDependencies,
		satisfies,
		tempestRequirement,
	} from "$lib/utils/deps";
	import { renderUntrustedMarkdown } from "$lib/utils/markdown";
	import { describeCompat, isCompatible } from "$lib/utils/version";
	import BugReportModal from "./BugReportModal.svelte";
	import RepoModIcon from "./RepoModIcon.svelte";
	import RepoTrustBadge from "./RepoTrustBadge.svelte";
	import type { RepoVersion } from "$lib/queries/repo";

	interface Props {
		modId: string;
		patch?: string;
		tab?: "readme" | "versions";
		onSelectMod?: (modId: string) => void;
		onFilterTag?: (tag: string) => void;
	}

	let { modId, patch, tab = $bindable("readme"), onSelectMod, onFilterTag }: Props = $props();

	const modQuery = createRepoModQuery(() => modId);
	const versionsQuery = createRepoVersionsQuery(() => modId);
	const about = createAboutInfoQuery();

	let installing = $state<string | null>(null);
	let bugOpen = $state(false);
	let shotIndex = $state(0);

	$effect(() => {
		void modId;
		shotIndex = 0;
	});

	const repoMod = $derived(modQuery.data ?? null);
	const versions = $derived((versionsQuery.data ?? []).filter((v) => v.status === "approved"));
	const primaryVersion = $derived(
		selectPrimaryVersion(versions, repoMod?.latest, versionsQuery.isPending, patch),
	);
	const screenshots = $derived(repoMod?.latest?.assets?.screenshots ?? []);
	const heroArt = $derived(repoMod?.latest?.assets?.banner ?? screenshots[0] ?? null);
	const readmeHtml = $derived(repoMod?.readme ? renderUntrustedMarkdown(repoMod.readme) : "");

	const rawDeps = $derived(primaryVersion?.dependencies ?? []);
	const requires = $derived(modDependencies(rawDeps));
	const needsTempest = $derived(tempestRequirement(rawDeps));
	const tempestTooOld = $derived(
		needsTempest !== undefined &&
			!!about.data?.appVersion &&
			!satisfies(about.data.appVersion, needsTempest),
	);
	const incompatible = $derived(primaryVersion?.incompatible ?? []);
	const deprecation = $derived(deprecationOf(undefined, repoMod ?? undefined));
	const aiOpens = $derived(hasExpandableAiDisclosure(repoMod));

	const latestVersion = $derived(primaryVersion ?? repoMod?.latest ?? null);
	const latestCompat = $derived(latestVersion ? describeCompat(latestVersion.compat) : "");
	const sideText = $derived.by(() => {
		const side = latestVersion?.side;
		if (side === "server") return m.repo_fact_side_server();
		if (side === "client") return m.repo_fact_side_client();
		if (side === "both") return m.repo_fact_side_both();
		return null;
	});

	async function install(v: RepoVersion) {
		if (installing) return;
		const target = await pickCompatibleInstance({ compat: v.compat });
		if (!target) return;
		installing = v.version;
		try {
			await installFromRepo(target.path, modId, v.version, repoMod?.name ?? modId, {
				sha256: v.sha256,
			});
		} finally {
			installing = null;
		}
	}

	function stepShot(delta: number) {
		if (screenshots.length <= 1) return;
		shotIndex = (shotIndex + delta + screenshots.length) % screenshots.length;
	}
</script>

<div class="@container w-full px-6 py-5">
	{#if modQuery.isPending && !repoMod}
		<div class="flex flex-col gap-5" aria-busy="true">
			<div
				data-panel
				class="bg-base-200 border-base-300 rounded-box loading-shimmer flex items-center gap-5 border p-6"
			>
				<div class="bg-base-300 size-16 shrink-0 rounded-xl"></div>
				<div class="flex flex-1 flex-col gap-2">
					<div class="bg-base-300 h-6 w-56 rounded"></div>
					<div class="bg-base-300 h-4 w-2/3 rounded"></div>
					<div class="bg-base-300 h-3 w-40 rounded"></div>
				</div>
			</div>
			<div class="grid items-start gap-6 @4xl:grid-cols-[minmax(0,1fr)_20rem]">
				<div
					data-panel
					class="bg-base-200 border-base-300 rounded-box loading-shimmer h-80 border p-6"
				></div>
				<div
					data-panel
					class="bg-base-200 border-base-300 rounded-box loading-shimmer h-56 border p-4"
				></div>
			</div>
		</div>
	{:else if !repoMod}
		<div
			data-panel
			class="bg-base-200 border-base-300 rounded-box text-base-content/60 flex flex-col items-center gap-3 border py-20 text-center"
		>
			<Icon icon={SearchXIcon} size={40} />
			<p class="text-sm">{m.repo_unreachable()}</p>
			<button class="btn btn-sm" onclick={() => modQuery.refetch()}>
				<Icon icon={RefreshCwIcon} size={14} />
				{m.common_retry()}
			</button>
		</div>
	{:else}
		<div class="flex flex-col gap-5">
			<!-- Full-width hero header -->
			<section
				data-panel
				class="bg-base-200 border-base-300 rounded-box relative isolate overflow-hidden border"
			>
				{#if heroArt}
					<img
						src={heroArt.url}
						alt=""
						draggable="false"
						class="pointer-events-none absolute inset-0 -z-10 size-full object-cover opacity-30 select-none"
					/>
					<div
						class="from-base-200 via-base-200/90 to-base-200/50 absolute inset-0 -z-10 bg-linear-to-r from-25% via-60%"
					></div>
				{/if}

				<div
					class="flex flex-col gap-4 p-5 @3xl:flex-row @3xl:items-center @3xl:gap-6 @3xl:p-6"
				>
					<RepoModIcon mod={repoMod} size={64} class="rounded-xl shadow-md" />
					<div class="flex min-w-0 flex-1 flex-col gap-1.5">
						<h1 class="text-2xl leading-tight font-bold tracking-tight @3xl:text-3xl">
							{repoMod.name}
						</h1>
						<p class="text-base-content/80 text-sm @3xl:text-base">{repoMod.summary}</p>
						<div class="flex flex-wrap items-center gap-2 pt-0.5 text-sm">
							<span class="text-base-content/75 flex items-center gap-1.5">
								{#if repoMod.owner.avatar}
									<img
										src={repoMod.owner.avatar}
										alt=""
										class="size-4 rounded-full"
									/>
								{/if}
								{repoMod.owner.displayName}
							</span>
							{#if repoMod.featured}
								<span
									class="badge badge-warning badge-soft badge-sm gap-1"
									title={m.repo_featured_hint()}
								>
									<Icon icon={StarIcon} size={11} class="fill-current" />
									{m.repo_featured()}
								</span>
							{/if}
							<RepoTrustBadge latest={repoMod.latest} />
							<span
								class="badge badge-ghost bg-base-content/10 badge-sm border-transparent"
							>
								{kindLabel(repoMod.kind)}
							</span>
							{#if repoMod.meme}
								<span
									class="badge badge-ghost bg-base-content/10 badge-sm gap-1 border-transparent"
								>
									<Icon icon={SmileIcon} size={11} />
									{m.repo_meme()}
								</span>
							{/if}
							{#if repoMod.latest?.side === "server"}
								<span
									class="badge badge-ghost bg-base-content/10 badge-sm border-transparent"
									title={m.repo_side_server_hint()}
								>
									{m.repo_side_server()}
								</span>
							{/if}
						</div>
					</div>

					<div class="flex shrink-0 flex-wrap items-center gap-2">
						<button
							class="btn btn-sm"
							title={m.repo_bug_get_help()}
							onclick={() => (bugOpen = true)}
						>
							<Icon icon={LifeBuoy} size={14} />
							{m.repo_bug_get_help()}
						</button>
						<button
							class="btn btn-sm"
							title={m.repo_open_in_browser()}
							onclick={() => openUrl(repoMod.url)}
						>
							<Icon icon={ExternalLinkIcon} size={14} />
							{m.repo_open_in_browser()}
						</button>
						{#if primaryVersion}
							{#if tempestTooOld}
								<span
									class="badge badge-warning"
									title={m.deps_needs_tempest({
										requirement: needsTempest ?? "",
										version: about.data?.appVersion ?? "",
									})}
								>
									{m.repo_needs_newer_tempest({
										requirement: needsTempest ?? "",
									})}
								</span>
							{:else}
								<button
									class="btn btn-primary min-w-32"
									disabled={installing !== null}
									title={`v${primaryVersion.version}`}
									onclick={() => install(primaryVersion)}
								>
									{#if installing === primaryVersion.version}
										<span class="loading loading-spinner loading-xs"></span>
									{:else}
										<Icon icon={DownloadIcon} size={15} />
									{/if}
									{m.repo_install()}
								</button>
							{/if}
						{/if}
					</div>
				</div>
			</section>

			{#if repoMod.aiDisclosure}
				<details class="group bg-base-200 border-base-300 rounded-box border text-sm">
					<summary
						class="flex cursor-pointer list-none items-start gap-3 px-4 py-2.5 [&::-webkit-details-marker]:hidden"
					>
						<span class="badge badge-primary badge-soft badge-sm shrink-0 gap-1">
							<Icon icon={SparklesIcon} size={12} />
							{m.repo_uses_ai()}
						</span>
						<span class="text-base-content/80 min-w-0 flex-1">
							<span
								class="line-clamp-1 wrap-anywhere group-open:line-clamp-none group-open:whitespace-pre-line"
								>{repoMod.aiDisclosure}</span
							>
							{#if repoMod.aiDisclosureLocked}
								<span
									class="text-base-content/60 mt-1 hidden text-xs group-open:block"
									>{m.repo_ai_by_moderators()}</span
								>
							{/if}
						</span>
						{#if aiOpens}
							<Icon
								icon={ChevronDownIcon}
								size={16}
								class="text-base-content/60 mt-0.5 shrink-0 group-open:rotate-180"
							/>
						{/if}
					</summary>
				</details>
			{/if}

			{#if deprecation}
				<div role="alert" class="alert alert-warning alert-soft text-sm">
					<Icon icon={TriangleAlertIcon} size={16} />
					<span class="wrap-break-word">{describeDeprecation(deprecation)}</span>
					{#if deprecation.replacement}
						{@const replacement = deprecation.replacement}
						<button class="btn btn-sm" onclick={() => onSelectMod?.(replacement)}>
							{m.mod_deprecated_view({ id: replacement })}
						</button>
					{/if}
				</div>
			{/if}

			<!-- Full-width two-column workspace -->
			<div
				class="grid items-start gap-6 @4xl:grid-cols-[minmax(0,1fr)_20rem] @6xl:grid-cols-[minmax(0,1fr)_22rem]"
			>
				<div class="flex min-w-0 flex-col gap-4">
					<div role="tablist" class="tabs tabs-border">
						<button
							role="tab"
							class="tab"
							class:tab-active={tab === "readme"}
							onclick={() => (tab = "readme")}
						>
							{m.repo_tab_readme()}
						</button>
						<button
							role="tab"
							class="tab"
							class:tab-active={tab === "versions"}
							onclick={() => (tab = "versions")}
						>
							{m.repo_tab_versions({ count: versions.length })}
						</button>
					</div>

					{#if tab === "readme"}
						{#if screenshots.length > 0}
							{@const activeShot = Math.min(shotIndex, screenshots.length - 1)}
							{@const shot = screenshots[activeShot]!}
							<figure
								data-panel
								class="bg-base-200 border-base-300 rounded-box flex flex-col gap-3 border p-4"
							>
								<div
									class="bg-base-300 rounded-field relative aspect-video max-h-[480px] w-full overflow-hidden"
								>
									{#key shot.url}
										<img
											src={shot.url}
											alt={shot.caption ?? ""}
											class="absolute inset-0 h-full w-full object-contain"
										/>
									{/key}
									{#if screenshots.length > 1}
										<button
											type="button"
											class="btn btn-circle btn-sm bg-base-100/80 hover:bg-base-100 border-base-300 absolute top-1/2 left-3 -translate-y-1/2"
											aria-label={m.repo_previous_preview()}
											onclick={() => stepShot(-1)}
										>
											<Icon icon={ArrowLeft01Icon} size={16} />
										</button>
										<button
											type="button"
											class="btn btn-circle btn-sm bg-base-100/80 hover:bg-base-100 border-base-300 absolute top-1/2 right-3 -translate-y-1/2"
											aria-label={m.repo_next_preview()}
											onclick={() => stepShot(1)}
										>
											<Icon icon={ArrowRight01Icon} size={16} />
										</button>
										<span
											class="bg-base-100/80 text-base-content/80 rounded-field absolute right-3 bottom-3 px-2 py-0.5 text-xs tabular-nums"
										>
											{activeShot + 1} / {screenshots.length}
										</span>
									{/if}
								</div>
								{#if shot.caption}
									<figcaption class="text-base-content/70 text-xs">
										{shot.caption}
									</figcaption>
								{/if}
								{#if screenshots.length > 1}
									<div class="flex gap-2 overflow-x-auto pb-0.5">
										{#each screenshots as s, i (s.url)}
											<button
												type="button"
												class="rounded-field aspect-video w-28 shrink-0 cursor-pointer overflow-hidden border-2 transition-opacity {i ===
												activeShot
													? 'border-primary'
													: 'border-transparent opacity-60 hover:opacity-100'}"
												aria-label={s.caption || `${i + 1}`}
												aria-current={i === activeShot ? "true" : undefined}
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
							<section
								data-panel
								class="bg-base-200 border-base-300 rounded-box flex h-40 items-center justify-center border p-6"
							>
								<span class="loading loading-spinner loading-md opacity-30"></span>
							</section>
						{:else if repoMod.readme}
							<section
								data-panel
								class="bg-base-200 border-base-300 rounded-box border p-6"
							>
								<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
								<article
									class="prose prose-sm @3xl:prose-base max-w-none"
									onclick={openProseLink}
								>
									{@html readmeHtml}
								</article>
							</section>
						{:else if screenshots.length === 0}
							<div
								data-panel
								class="bg-base-200 border-base-300 rounded-box text-base-content/50 border py-16 text-center text-sm italic"
							>
								{m.mod_details_no_readme()}
							</div>
						{/if}
					{:else if versionsQuery.isPending}
						<section
							data-panel
							class="bg-base-200 border-base-300 rounded-box flex h-40 items-center justify-center border p-6"
						>
							<span class="loading loading-spinner loading-md opacity-30"></span>
						</section>
					{:else}
						<ul
							data-panel
							class="bg-base-200 border-base-300 rounded-box divide-base-300 divide-y overflow-hidden border"
						>
							{#each versions as v, i (v.id)}
								{@const ok = isCompatible(v.compat, patch)}
								{@const compat = describeCompat(v.compat)}
								<li class="flex items-start gap-4 px-5 py-4">
									<div class="min-w-0 flex-1">
										<div
											class="flex flex-wrap items-baseline gap-x-2.5 gap-y-1"
										>
											<span
												class="font-mono font-semibold"
												class:opacity-50={!ok}>v{v.version}</span
											>
											{#if i === 0}
												<span
													class="border-base-content/15 text-base-content/60 rounded border px-1.5 py-0.5 text-[10px] font-semibold tracking-wide uppercase"
												>
													{m.repo_latest()}
												</span>
											{/if}
											<span class="text-base-content/60 text-xs">
												{#if v.publishedAt}{new Date(
														v.publishedAt,
													).toLocaleDateString()} ·{/if}
												{compat === "all"
													? m.repo_any_patch()
													: m.repo_patch({ patch: compat || "–" })} · {formatBytes(
													v.size,
												)}
												{#if v.downloads > 0}
													· {m.repo_downloads({
														count: v.downloads,
													})}
												{/if}
											</span>
										</div>
										{#if v.changelog}
											<p
												class="text-base-content/75 mt-1.5 text-sm whitespace-pre-line"
											>
												{v.changelog}
											</p>
										{/if}
									</div>
									<div class="flex shrink-0 items-center pt-0.5">
										{#if !ok}
											<span class="text-base-content/50 text-xs">
												{m.repo_incompatible({ patch: patch ?? "" })}
											</span>
										{:else}
											<button
												class="btn btn-sm btn-primary"
												disabled={installing !== null}
												onclick={() => install(v)}
											>
												{#if installing === v.version}
													<span class="loading loading-spinner loading-xs"
													></span>
												{:else}
													<Icon icon={DownloadIcon} size={14} />
												{/if}
												{m.repo_install()}
											</button>
										{/if}
									</div>
								</li>
							{:else}
								<li class="text-base-content/60 px-5 py-4 text-sm">
									{m.repo_no_published_version()}
								</li>
							{/each}
						</ul>
					{/if}
				</div>

				<!-- Metadata sidebar -->
				<aside class="flex flex-col gap-4 @4xl:sticky @4xl:top-5">
					<section data-panel class="bg-base-200 border-base-300 rounded-box border p-4">
						<h2 class="mb-3 text-sm font-semibold">{m.repo_details()}</h2>
						<dl class="grid grid-cols-2 gap-x-4 gap-y-3 text-sm">
							<div class="min-w-0">
								<dt class="text-base-content/60 text-xs">{m.repo_author()}</dt>
								<dd class="mt-0.5 flex items-center gap-1.5 truncate font-medium">
									{#if repoMod.owner.avatar}
										<img
											src={repoMod.owner.avatar}
											alt=""
											class="size-4 shrink-0 rounded-full"
										/>
									{/if}
									<span class="truncate">{repoMod.owner.displayName}</span>
								</dd>
							</div>
							<div>
								<dt class="text-base-content/60 text-xs">
									{m.repo_fact_installs()}
								</dt>
								<dd
									class="mt-0.5 font-medium tabular-nums"
									title={m.repo_downloads({ count: repoMod.downloads })}
								>
									{formatCount(repoMod.downloads)}
								</dd>
							</div>
							<div>
								<dt class="text-base-content/60 text-xs">
									{m.repo_fact_updated()}
								</dt>
								<dd
									class="mt-0.5 font-medium"
									title={formatDateTime(repoMod.updatedAt)}
								>
									{relativeDate(repoMod.updatedAt)}
								</dd>
							</div>
							<div>
								<dt class="text-base-content/60 text-xs">{m.repo_kind()}</dt>
								<dd class="mt-0.5 font-medium" title={kindHint(repoMod.kind)}>
									{kindLabel(repoMod.kind)}
								</dd>
							</div>
							{#if latestVersion}
								<div>
									<dt class="text-base-content/60 text-xs">
										{m.common_version()}
									</dt>
									<dd class="mt-0.5 font-mono font-medium">
										v{latestVersion.version}
									</dd>
								</div>
								<div>
									<dt class="text-base-content/60 text-xs">
										{m.repo_size_label()}
									</dt>
									<dd class="mt-0.5 font-medium tabular-nums">
										{formatBytes(latestVersion.size)}
									</dd>
								</div>
								<div>
									<dt class="text-base-content/60 text-xs">
										{m.repo_fact_works_on()}
									</dt>
									<dd class="mt-0.5 font-medium">
										{latestCompat === "all"
											? m.repo_any_patch()
											: latestCompat || "–"}
									</dd>
								</div>
								{#if sideText}
									<div>
										<dt class="text-base-content/60 text-xs">
											{m.repo_fact_runs_on()}
										</dt>
										<dd class="mt-0.5 font-medium">{sideText}</dd>
									</div>
								{/if}
							{/if}
						</dl>
					</section>

					{#if requires.length > 0 || needsTempest !== undefined || incompatible.length > 0}
						<section
							data-panel
							class="bg-base-200 border-base-300 rounded-box flex flex-col gap-3 border p-4"
						>
							{#if requires.length > 0 || needsTempest !== undefined}
								<div>
									<h2 class="mb-2 text-sm font-semibold">{m.repo_requires()}</h2>
									<div class="flex flex-wrap gap-1.5">
										{#if needsTempest !== undefined}
											<span
												class="badge badge-ghost bg-base-content/10 badge-sm border-transparent font-mono"
											>
												{m.repo_requires_tempest({
													requirement: describeRequirement(needsTempest),
												})}
											</span>
										{/if}
										{#each requires as dep (dep.id)}
											{#if onSelectMod}
												<button
													type="button"
													class="badge badge-ghost bg-base-content/10 hover:bg-base-300 badge-sm cursor-pointer border-transparent font-mono"
													onclick={() => onSelectMod(dep.id)}
												>
													{dep.id}
													{describeRequirement(dep.requirement)}
												</button>
											{:else}
												<span
													class="badge badge-ghost bg-base-content/10 badge-sm border-transparent font-mono"
												>
													{dep.id}
													{describeRequirement(dep.requirement)}
												</span>
											{/if}
										{/each}
									</div>
								</div>
							{/if}

							{#if incompatible.length > 0}
								<div>
									<h2 class="mb-2 text-sm font-semibold">
										{m.repo_incompatible_with()}
									</h2>
									<div class="flex flex-wrap gap-1.5">
										{#each incompatible as other (other.id)}
											<span
												class="badge badge-ghost bg-base-content/10 badge-sm border-transparent font-mono"
											>
												{other.id}
												{other.requirement}
											</span>
										{/each}
									</div>
								</div>
							{/if}
						</section>
					{/if}

					{#if repoMod.tags.length > 0}
						<section
							data-panel
							class="bg-base-200 border-base-300 rounded-box border p-4"
						>
							<h2 class="mb-2.5 text-sm font-semibold">{m.repo_tags()}</h2>
							<div class="flex flex-wrap gap-1.5">
								{#each repoMod.tags as tag (tag)}
									{#if onFilterTag}
										<button
											type="button"
											class="badge badge-ghost bg-base-content/10 hover:bg-base-300 badge-sm cursor-pointer border-transparent"
											onclick={() => onFilterTag(tag)}
										>
											#{tag}
										</button>
									{:else}
										<span
											class="badge badge-ghost bg-base-content/10 badge-sm border-transparent"
										>
											#{tag}
										</span>
									{/if}
								{/each}
							</div>
						</section>
					{/if}
				</aside>
			</div>
		</div>
	{/if}
</div>

{#if repoMod}
	<BugReportModal
		bind:open={bugOpen}
		{modId}
		versions={versions.map((v) => v.version)}
		defaultGameVersion={patch ?? ""}
	/>
{/if}
