<script lang="ts">
	import { CopyIcon, ExternalLinkIcon, RssIcon, SparklesIcon } from "@hugeicons/core-free-icons";
	import { Tabs } from "bits-ui";
	import ContextMenu from "$lib/components/ui/ContextMenu.svelte";
	import Icon from "$lib/components/ui/Icon.svelte";
	import { m } from "$lib/paraglide/messages";
	import { openUrl } from "$lib/platform/api";
	import { BLOG_URL, createBlogFeedQuery } from "$lib/queries/feed";
	import { createReleasesQuery } from "$lib/queries/release";
	import { localeState } from "$lib/stores/locale.svelte";
	import { lastSeenNewsLink, lastSeenReleaseVersion } from "$lib/stores/news.svelte";
	import { addToast } from "$lib/stores/ui.svelte";
	import { renderUntrustedMarkdown } from "$lib/utils/markdown";

	type NewsTab = "news" | "updates";

	const RELEASES_URL = "https://github.com/LowRezStudio/Tempest/releases";

	const feedQuery = createBlogFeedQuery();
	const releasesQuery = createReleasesQuery();

	const posts = $derived(feedQuery.data ?? []);
	const releases = $derived(releasesQuery.data ?? []);

	let activeTab = $state<NewsTab>("news");
	let failedImages = $state<Record<string, boolean>>({});

	const tabs: { name: string; value: NewsTab }[] = $derived([
		{ name: m.nav_news_blog_tab(), value: "news" },
		{ name: m.nav_news_updates_tab(), value: "updates" },
	]);

	$effect(() => {
		if (posts[0]?.link) lastSeenNewsLink.value = posts[0].link;
		if (releases[0]?.version) lastSeenReleaseVersion.value = releases[0].version;
	});

	function formatDate(raw: string): string {
		const date = new Date(raw);
		if (!raw || Number.isNaN(date.getTime())) return "";
		return new Intl.DateTimeFormat(localeState.current, { dateStyle: "medium" }).format(date);
	}

	function handleProseClick(event: MouseEvent) {
		const anchor = event.target instanceof Element ? event.target.closest("a") : null;
		const href = anchor?.getAttribute("href");
		if (!href) return;
		event.preventDefault();
		void openUrl(href);
	}

	async function copyLink(url: string) {
		try {
			await navigator.clipboard.writeText(url);
			addToast({ message: m.common_copied(), tone: "success" });
		} catch {
			addToast({ message: m.common_copy_failed(), tone: "error" });
		}
	}
</script>

<div class="@container h-full scrollbar-gutter-stable overflow-y-auto">
	<div class="mx-auto flex w-full max-w-6xl flex-col gap-6 px-4 py-6">
		<div class="border-base-300 flex items-center justify-between gap-2 border-b">
			<Tabs.Root value={activeTab} onValueChange={(tab) => (activeTab = tab as NewsTab)}>
				<Tabs.List class="tabs tabs-border">
					{#each tabs as tab (tab.value)}
						<Tabs.Trigger value={tab.value} class="tab data-[state=active]:tab-active">
							{tab.name}
						</Tabs.Trigger>
					{/each}
				</Tabs.List>
			</Tabs.Root>
			{#if activeTab === "news"}
				<button
					type="button"
					class="btn btn-ghost btn-sm"
					onclick={() => void openUrl(BLOG_URL)}
				>
					{m.common_see_all()}
					<Icon icon={ExternalLinkIcon} size={14} />
				</button>
			{:else}
				<button
					type="button"
					class="btn btn-ghost btn-sm"
					onclick={() => void openUrl(RELEASES_URL)}
				>
					{m.home_releasenotes_more()}
					<Icon icon={ExternalLinkIcon} size={14} />
				</button>
			{/if}
		</div>
		{#if activeTab === "news"}
			{#if feedQuery.isPending && posts.length === 0}
				<div class="grid grid-cols-1 gap-4 @md:grid-cols-2 @4xl:grid-cols-3">
					{#each [0, 1, 2, 3, 4, 5] as idx (idx)}
						<div
							data-panel
							class="card card-border bg-base-200 border-base-300 overflow-hidden"
							aria-hidden="true"
						>
							<div class="loading-shimmer aspect-video w-full"></div>
							<div class="card-body gap-2 p-4">
								<div class="loading-shimmer h-3 w-24 rounded"></div>
								<div class="loading-shimmer h-5 w-4/5 rounded"></div>
								<div class="loading-shimmer h-3 w-full rounded"></div>
							</div>
						</div>
					{/each}
				</div>
			{:else if posts.length === 0}
				<div
					data-panel
					class="bg-base-200 border-base-300 rounded-box text-base-content/60 flex flex-col items-center gap-2 border py-16 text-center"
				>
					<Icon icon={RssIcon} size={32} class="opacity-40" />
					<p class="text-sm">{m.home_feed_unavailable()}</p>
				</div>
			{:else}
				{@const featured = posts.length > 1 ? posts[0] : undefined}
				{@const gridPosts = featured ? posts.slice(1) : posts}

				{#if featured}
					<ContextMenu
						label={featured.title}
						items={[
							{
								label: m.context_open_in_browser(),
								icon: ExternalLinkIcon,
								onselect: () => void openUrl(featured.link),
							},
							{
								label: m.context_copy_link(),
								icon: CopyIcon,
								onselect: () => void copyLink(featured.link),
							},
						]}
					>
						{#snippet children(menuProps)}
							<button
								{...menuProps}
								type="button"
								data-panel
								class="card card-border @3xl:card-side bg-base-200 border-base-300 hover:border-primary/40 group w-full cursor-pointer overflow-hidden text-left transition-colors"
								onclick={() => void openUrl(featured.link)}
							>
								<figure
									class="bg-base-300 relative aspect-video w-full shrink-0 overflow-hidden @3xl:aspect-auto @3xl:w-2/5"
								>
									{#if featured.image && !failedImages[featured.link]}
										<img
											src={featured.image}
											alt=""
											draggable="false"
											class="size-full object-cover transition-transform duration-300 group-hover:scale-[1.03]"
											onerror={() => (failedImages[featured.link] = true)}
										/>
									{:else}
										<span
											class="text-base-content/30 flex size-full min-h-48 items-center justify-center"
										>
											<Icon icon={RssIcon} size={36} />
										</span>
									{/if}
								</figure>
								<div class="card-body justify-center gap-2 p-6">
									<div
										class="text-base-content/60 flex items-center gap-2 text-xs"
									>
										<span>{formatDate(featured.pubDate)}</span>
										<Icon
											icon={ExternalLinkIcon}
											size={12}
											class="opacity-0 transition-opacity group-hover:opacity-100"
										/>
									</div>
									<h2
										class="card-title text-xl leading-snug font-bold group-hover:underline"
									>
										{featured.title}
									</h2>
									{#if featured.description}
										<p class="text-base-content/75 line-clamp-3 text-sm">
											{featured.description}
										</p>
									{/if}
								</div>
							</button>
						{/snippet}
					</ContextMenu>
				{/if}

				<div class="grid grid-cols-1 gap-4 @md:grid-cols-2 @4xl:grid-cols-3">
					{#each gridPosts as post (post.link)}
						<ContextMenu
							label={post.title}
							items={[
								{
									label: m.context_open_in_browser(),
									icon: ExternalLinkIcon,
									onselect: () => void openUrl(post.link),
								},
								{
									label: m.context_copy_link(),
									icon: CopyIcon,
									onselect: () => void copyLink(post.link),
								},
							]}
						>
							{#snippet children(menuProps)}
								<button
									{...menuProps}
									type="button"
									data-panel
									class="card card-border bg-base-200 border-base-300 hover:border-primary/40 group cursor-pointer overflow-hidden text-left transition-colors"
									onclick={() => void openUrl(post.link)}
								>
									<figure
										class="bg-base-300 relative aspect-video w-full overflow-hidden"
									>
										{#if post.image && !failedImages[post.link]}
											<img
												src={post.image}
												alt=""
												draggable="false"
												class="size-full object-cover transition-transform duration-300 group-hover:scale-[1.03]"
												onerror={() => (failedImages[post.link] = true)}
											/>
										{:else}
											<span
												class="text-base-content/30 flex size-full items-center justify-center"
											>
												<Icon icon={RssIcon} size={28} />
											</span>
										{/if}
									</figure>
									<div class="card-body gap-2 p-4">
										<div
											class="text-base-content/60 flex items-center justify-between gap-2 text-xs"
										>
											<span>{formatDate(post.pubDate)}</span>
											<Icon
												icon={ExternalLinkIcon}
												size={12}
												class="opacity-0 transition-opacity group-hover:opacity-100"
											/>
										</div>
										<h3
											class="card-title line-clamp-2 text-base leading-snug group-hover:underline"
										>
											{post.title}
										</h3>
										{#if post.description}
											<p class="text-base-content/70 line-clamp-3 text-sm">
												{post.description}
											</p>
										{/if}
									</div>
								</button>
							{/snippet}
						</ContextMenu>
					{/each}
				</div>
			{/if}
		{:else if releasesQuery.isPending && releases.length === 0}
			<div class="flex flex-col gap-4">
				{#each [0, 1, 2] as idx (idx)}
					<div
						data-panel
						class="card card-border bg-base-200 border-base-300"
						aria-hidden="true"
					>
						<div class="card-body gap-3 p-5">
							<div class="loading-shimmer h-5 w-32 rounded"></div>
							<div class="loading-shimmer h-4 w-full rounded"></div>
							<div class="loading-shimmer h-4 w-3/4 rounded"></div>
						</div>
					</div>
				{/each}
			</div>
		{:else if releases.length === 0}
			<div
				data-panel
				class="bg-base-200 border-base-300 rounded-box text-base-content/60 flex flex-col items-center gap-2 border py-16 text-center"
			>
				<Icon icon={SparklesIcon} size={32} class="opacity-40" />
				<p class="text-sm">{m.home_releasenotes_unavailable()}</p>
			</div>
		{:else}
			<div class="flex flex-col gap-4">
				{#each releases as release (release.version)}
					<article data-panel class="card card-border bg-base-200 border-base-300">
						<div class="card-body gap-3 p-5">
							<div class="flex flex-wrap items-center justify-between gap-2">
								<div class="flex items-center gap-2.5">
									<span
										class="badge badge-primary badge-soft font-mono tabular-nums"
									>
										v{release.version}
									</span>
									<span class="text-base-content/60 text-xs">
										{formatDate(release.pub_date)}
									</span>
								</div>
								<button
									type="button"
									class="btn btn-ghost btn-xs text-base-content/70"
									onclick={() =>
										void openUrl(
											release.url ??
												"https://github.com/LowRezStudio/Tempest/releases/latest",
										)}
								>
									{m.home_releasenotes_more()}
									<Icon icon={ExternalLinkIcon} size={12} />
								</button>
							</div>
							{#if release.body}
								<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
								<div class="prose prose-sm max-w-none" onclick={handleProseClick}>
									{@html renderUntrustedMarkdown(release.body)}
								</div>
							{/if}
						</div>
					</article>
				{/each}
			</div>
		{/if}
	</div>
</div>
