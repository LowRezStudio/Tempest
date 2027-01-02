<script lang="ts">
	import {
		Alert02Icon,
		ArrowDownToLineIcon,
		CircleCheckIcon,
		Loading03Icon,
		RefreshCwIcon,
	} from "@hugeicons/core-free-icons";
	import { Progress } from "bits-ui";
	import Icon from "$lib/components/ui/Icon.svelte";
	import Modal from "$lib/components/ui/Modal.svelte";
	import { openProseLink } from "$lib/mods/repoDetails";
	import { m } from "$lib/paraglide/messages";
	import { createReleasesQuery, type Release } from "$lib/queries/release";
	import { updaterStore } from "$lib/stores/updater.svelte";
	import { compareSemver } from "$lib/utils/deps";
	import { renderUntrustedMarkdown } from "$lib/utils/markdown";

	let isOpen = $state(false);
	const canInstall = $derived(updaterStore.update?.canInstall ?? false);

	const releasesQuery = createReleasesQuery(() => updaterStore.status === "available");
	// Every release the update brings, newest first: one that skips versions shows theirs too. The
	// update's own notes come from the updater, the list may not have caught up with it yet.
	const releaseNotes = $derived.by((): Pick<Release, "version" | "body">[] => {
		const update = updaterStore.update;
		if (!update) return [];
		const releases = releasesQuery.data ?? [];
		const latest =
			update.notes ?? releases.find((r) => r.version === update.version)?.body ?? "";
		const skipped = releases.filter(
			(r) =>
				compareSemver(r.version, update.currentVersion) > 0 &&
				compareSemver(r.version, update.version) < 0,
		);
		return [{ version: update.version, body: latest }, ...skipped].filter((r) => r.body);
	});

	// Synchronize local open state with updaterStore.isOpen
	$effect(() => {
		isOpen = updaterStore.isOpen;
	});

	$effect(() => {
		updaterStore.isOpen = isOpen;
	});
</script>

<Modal bind:open={isOpen} title={m.updater_title()} class="max-w-md">
	<div class="flex flex-col gap-4 py-2">
		{#if updaterStore.status === "checking"}
			<div class="flex flex-col items-center justify-center gap-3 py-6">
				<Icon icon={Loading03Icon} size={40} class="text-primary animate-spin" />
				<p class="text-sm font-medium">{m.updater_checking()}</p>
			</div>
		{:else if updaterStore.status === "up-to-date"}
			<div class="flex flex-col items-center justify-center gap-3 py-6 text-center">
				<Icon icon={CircleCheckIcon} size={48} class="text-success" />
				<h3 class="text-lg font-bold">{m.updater_uptodate_title()}</h3>
				<p class="text-base-content/70 text-sm">
					{m.updater_uptodate_desc()}
				</p>
			</div>
		{:else if updaterStore.status === "available" && updaterStore.update}
			<div class="flex flex-col gap-4">
				<div class="flex items-start gap-3">
					<div class="bg-primary/10 text-primary shrink-0 rounded-xl p-3">
						<Icon icon={ArrowDownToLineIcon} size={24} />
					</div>
					<div>
						<h3 class="text-base font-bold">{m.updater_available_title()}</h3>
						<p class="text-base-content/60 text-sm">
							{#if canInstall}
								{m.updater_available_desc_win()}
							{:else}
								{m.updater_available_desc_other()}
							{/if}
						</p>
					</div>
				</div>

				<div class="bg-base-200 flex items-center gap-2 rounded-lg p-3 text-sm">
					<span class="font-medium">{m.updater_version()}</span>
					<span class="badge badge-neutral">{updaterStore.update.currentVersion}</span>
					<span class="text-base-content/40">➔</span>
					<span class="badge badge-primary font-semibold"
						>{updaterStore.update.version}</span
					>
				</div>

				{#if releaseNotes.length > 0}
					<div class="flex flex-col gap-1.5">
						<span class="text-base-content/70 text-xs font-semibold"
							>{m.updater_release_notes()}</span
						>
						<div
							class="bg-base-200 border-base-300 flex max-h-48 flex-col gap-3 overflow-y-auto rounded-lg border p-3 font-sans text-xs leading-relaxed"
						>
							{#each releaseNotes as release (release.version)}
								<div>
									{#if releaseNotes.length > 1}
										<p class="mb-0.5 font-semibold tabular-nums">
											v{release.version}
										</p>
									{/if}
									<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
									<div
										class="prose prose-sm max-w-none wrap-break-word"
										onclick={openProseLink}
									>
										{@html renderUntrustedMarkdown(release.body)}
									</div>
								</div>
							{/each}
						</div>
					</div>
				{/if}
			</div>
		{:else if updaterStore.status === "downloading" || updaterStore.status === "installing"}
			<div class="flex flex-col gap-4 py-4">
				<div class="flex items-center gap-3">
					<Icon icon={Loading03Icon} size={24} class="text-primary animate-spin" />
					<div>
						<h3 class="font-bold">
							{updaterStore.status === "downloading"
								? m.updater_downloading()
								: m.updater_installing()}
						</h3>
						<p class="text-base-content/60 text-xs">
							{#if updaterStore.status === "downloading" && updaterStore.contentLength}
								{m.updater_progress_bytes({
									received: (
										Math.round(
											(updaterStore.downloadedBytes / 1024 / 1024) * 10,
										) / 10
									).toString(),
									total: (
										Math.round(
											(updaterStore.contentLength / 1024 / 1024) * 10,
										) / 10
									).toString(),
								})}
							{:else if updaterStore.status === "downloading"}
								{m.updater_downloading_package()}
							{:else}
								{m.updater_applying_files()}
							{/if}
						</p>
					</div>
				</div>

				<Progress.Root
					value={updaterStore.contentLength ? updaterStore.progress : null}
					max={100}
					class="bg-base-200 relative h-2.5 w-full overflow-hidden rounded-full"
				>
					<div
						class="bg-primary h-full rounded-full transition-all duration-300"
						style={updaterStore.contentLength
							? `transform: translateX(-${100 - updaterStore.progress}%)`
							: `width: 33.333%`}
						class:animate-pulse={!updaterStore.contentLength}
					></div>
				</Progress.Root>

				{#if updaterStore.contentLength}
					<div class="flex justify-end font-mono text-xs opacity-70">
						{updaterStore.progress}%
					</div>
				{/if}
			</div>
		{:else if updaterStore.status === "relaunching"}
			<div class="flex flex-col items-center justify-center gap-3 py-8 text-center">
				<Icon icon={RefreshCwIcon} size={40} class="text-primary animate-spin" />
				<h3 class="text-lg font-bold">{m.updater_relaunching_title()}</h3>
				<p class="text-base-content/70 text-sm">
					{m.updater_relaunching_desc()}
				</p>
			</div>
		{:else if updaterStore.status === "error"}
			<div class="flex flex-col gap-4">
				<div class="text-error flex items-start gap-3">
					<Icon icon={Alert02Icon} size={24} class="mt-0.5 shrink-0" />
					<div>
						<h3 class="text-base font-bold">{m.updater_failed_title()}</h3>
						<p class="text-base-content/60 text-sm">{m.updater_failed_desc()}</p>
					</div>
				</div>

				{#if updaterStore.errorMessage}
					<div
						class="bg-error/10 border-error/20 text-error max-h-32 overflow-y-auto rounded-lg border p-3 font-mono text-xs"
					>
						{updaterStore.errorMessage}
					</div>
				{/if}
			</div>
		{/if}
	</div>

	{#snippet actions()}
		{#if updaterStore.status === "checking"}
			<button class="btn btn-ghost" disabled>
				{m.common_close()}
			</button>
		{:else if updaterStore.status === "relaunching"}
			<button class="btn btn-ghost" disabled>
				{m.common_close()}
			</button>
		{:else if updaterStore.status === "up-to-date"}
			<button class="btn btn-ghost" onclick={() => (isOpen = false)}>
				{m.common_close()}
			</button>
		{:else if updaterStore.status === "available" && updaterStore.update}
			{#if canInstall}
				<button class="btn btn-ghost" onclick={() => (isOpen = false)}>
					{m.updater_btn_remind()}
				</button>
				<button class="btn btn-primary gap-2" onclick={() => updaterStore.startUpdate()}>
					<Icon icon={ArrowDownToLineIcon} size={16} />
					{m.updater_btn_update_now()}
				</button>
			{:else}
				<button class="btn btn-ghost" onclick={() => (isOpen = false)}>
					{m.common_close()}
				</button>
			{/if}
		{:else if updaterStore.status === "downloading" || updaterStore.status === "installing"}
			<button class="btn btn-ghost" onclick={() => (isOpen = false)}>
				{m.common_close()}
			</button>
			<button class="btn btn-primary gap-2" disabled>
				<Icon icon={Loading03Icon} size={16} class="animate-spin" />
				{m.updater_btn_updating()}
			</button>
		{:else if updaterStore.status === "error"}
			<button class="btn btn-ghost" onclick={() => (isOpen = false)}>
				{m.common_close()}
			</button>
			{#if canInstall}
				{#if updaterStore.update}
					<button class="btn btn-primary" onclick={() => updaterStore.startUpdate()}>
						{m.updater_btn_retry()}
					</button>
				{:else}
					<button class="btn btn" onclick={() => updaterStore.checkForUpdates(false)}>
						{m.updater_btn_check_again()}
					</button>
				{/if}
			{:else}
				<button class="btn btn" onclick={() => updaterStore.checkForUpdates(false)}>
					{m.updater_btn_check_again()}
				</button>
			{/if}
		{/if}
	{/snippet}
</Modal>
