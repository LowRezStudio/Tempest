<script lang="ts">
	import {
		BoxIcon,
		CheckIcon,
		ClockIcon,
		DownloadIcon,
		FolderOpenIcon,
		GameController02Icon,
		HourglassIcon,
		SparklesIcon,
		StarIcon,
		TrashIcon,
		TriangleAlertIcon,
	} from "@hugeicons/core-free-icons";
	import ContextMenu, { type ContextMenuItem } from "$lib/components/ui/ContextMenu.svelte";
	import Icon from "$lib/components/ui/Icon.svelte";
	import { compatibleWith } from "$lib/mods/browse.svelte";
	import {
		cardImageOf,
		formatCount,
		formatDateTime,
		kindLabel,
		relativeDate,
		toneBadge,
	} from "$lib/mods/listing";
	import { pendingStatus } from "$lib/mods/pendingInstalls.svelte";
	import { describeDeprecation } from "$lib/mods/replacement";
	import { m } from "$lib/paraglide/messages";
	import { prefetchRepoMod } from "$lib/queries/repo";
	import { compareVersions, describeCompat } from "$lib/utils/version";
	import RepoModIcon from "./RepoModIcon.svelte";
	import RepoTrustBadge from "./RepoTrustBadge.svelte";
	import type { PendingInstall } from "$lib/mods/pendingInstalls.svelte";
	import type { RepoMod } from "$lib/queries/repo";

	interface Props {
		mod: RepoMod;
		/** Version installed in this instance, if any */
		installedVersion?: string;
		patch?: string;
		/** This mod's install in flight */
		pending?: PendingInstall;
		/** Version of this mod waiting in the install queue for the game to close */
		queuedVersion?: string;
		isRunning: boolean;
		onInstall: (mod: RepoMod) => void;
		onUninstall: (mod: RepoMod) => void;
		onOpen: (modId: string) => void;
		onOpenFolder?: (mod: RepoMod) => void;
	}

	let {
		mod,
		installedVersion,
		patch,
		pending,
		queuedVersion,
		isRunning,
		onInstall,
		onUninstall,
		onOpen,
		onOpenFolder,
	}: Props = $props();

	const image = $derived(cardImageOf(mod));
	const compatible = $derived(compatibleWith(mod, patch));
	const action = $derived.by(() => {
		if (!mod.latest) return null;
		if (installedVersion === undefined) return "install";
		return compareVersions(mod.latest.version, installedVersion) > 0 ? "update" : "installed";
	});
	// While the game runs an install still goes ahead: it waits in the install queue.
	const blockedReason = $derived(
		!compatible ? m.repo_incompatible({ patch: patch ?? "" }) : undefined,
	);
	const queued = $derived(!!queuedVersion && queuedVersion === mod.latest?.version);
	const compat = $derived(mod.latest ? describeCompat(mod.latest.compat) : "");

	let loaded = $state(false);
	function watchImage(img: HTMLImageElement) {
		// Already decoded from the cache: no load event comes.
		if (img.complete && img.naturalWidth > 0) loaded = true;
	}

	const menuItems = $derived.by((): ContextMenuItem[] => {
		const items: ContextMenuItem[] = [
			{
				label: m.context_view_details(),
				icon: BoxIcon,
				onselect: () => onOpen(mod.id),
			},
		];
		if (installedVersion !== undefined && onOpenFolder) {
			items.push({
				label: m.batch_open_folder(),
				icon: FolderOpenIcon,
				onselect: () => onOpenFolder(mod),
			});
		}
		if (action === "install" || action === "update") {
			items.push({
				label: action === "update" ? m.repo_update() : m.repo_install(),
				icon: DownloadIcon,
				disabled: !!blockedReason || !!pending || queued,
				onselect: () => onInstall(mod),
			});
		}
		if (action === "installed" && !isRunning) {
			items.push(
				{ type: "separator" },
				{
					label: m.repo_uninstall(),
					icon: TrashIcon,
					danger: true,
					disabled: !!pending,
					onselect: () => onUninstall(mod),
				},
			);
		}
		return items;
	});
</script>

<ContextMenu items={menuItems} label={mod.name}>
	{#snippet children(menuProps)}
		<div
			{...menuProps}
			class="hover:bg-base-300/40 @container relative flex items-center gap-4 p-3 transition-colors"
			class:pending-row={!!pending}
			class:installing={pending?.progress === null}
			aria-busy={pending ? "true" : undefined}
			style={pending
				? `--progress: ${pending.progress === null ? 100 : pending.progress * 100}%`
				: undefined}
		>
			<div class="hidden w-36 shrink-0 @xl:block">
				{#if image}
					<div
						class="bg-base-300 rounded-field relative aspect-video w-full overflow-hidden"
						class:loading-shimmer={!loaded}
					>
						<img
							src={image.thumbUrl ?? image.url}
							alt=""
							loading="lazy"
							decoding="async"
							use:watchImage
							onload={() => (loaded = true)}
							onerror={() => (loaded = true)}
							class="absolute inset-0 h-full w-full object-cover transition-opacity duration-300"
							class:opacity-0={!loaded}
						/>
					</div>
				{:else}
					<div
						class="bg-base-300/60 rounded-field flex aspect-video w-full items-center justify-center"
					>
						<RepoModIcon {mod} size={40} />
					</div>
				{/if}
			</div>
			<RepoModIcon {mod} size={40} class="@xl:hidden" />

			<div class="min-w-0 flex-1">
				<div class="flex min-w-0 items-center gap-2">
					<!-- The whole row opens the mod; the stretched link keeps it one tab stop. -->
					<button
						class="cursor-pointer truncate text-left font-semibold after:absolute after:inset-0 hover:underline"
						onpointerenter={() => prefetchRepoMod(mod.id)}
						onfocus={() => prefetchRepoMod(mod.id)}
						onclick={() => onOpen(mod.id)}
					>
						{mod.name}
					</button>
					{#if mod.featured}
						<span
							class="badge badge-warning badge-soft badge-sm shrink-0 gap-1"
							title={m.repo_featured_hint()}
						>
							<Icon icon={StarIcon} size={11} class="fill-current" />
							{m.repo_featured()}
						</span>
					{/if}
					<span class="shrink-0"><RepoTrustBadge latest={mod.latest} /></span>
					{#if mod.aiDisclosure}
						<span class="badge badge-sm shrink-0 gap-1 {toneBadge.neutral}">
							<Icon icon={SparklesIcon} size={12} />
							{m.repo_uses_ai()}
						</span>
					{/if}
					{#if mod.deprecated}
						<span
							class="badge badge-warning badge-soft badge-sm shrink-0"
							title={describeDeprecation(mod.deprecated)}>{m.mod_deprecated()}</span
						>
					{/if}
					{#if mod.latest?.side === "server"}
						<span
							class="badge badge-sm shrink-0 {toneBadge.neutral}"
							title={m.repo_side_server_hint()}>{m.repo_side_server()}</span
						>
					{/if}
				</div>
				<p class="text-base-content/70 line-clamp-1 text-sm">{mod.summary}</p>
				<div
					class="text-base-content/60 mt-1 flex items-center gap-x-3 overflow-hidden text-xs whitespace-nowrap"
				>
					<span class="flex items-center gap-1.5">
						{#if mod.owner.avatar}
							<img src={mod.owner.avatar} alt="" class="size-4 rounded-full" />
						{/if}
						{mod.owner.displayName}
					</span>
					<span>{kindLabel(mod.kind)}</span>
					<span
						class="flex items-center gap-1"
						title={m.repo_downloads({ count: mod.downloads })}
					>
						<Icon icon={DownloadIcon} size={12} />
						{formatCount(mod.downloads)}
					</span>
					<span
						class="hidden items-center gap-1 @2xl:flex"
						title={formatDateTime(mod.updatedAt)}
					>
						<Icon icon={ClockIcon} size={12} />
						{relativeDate(mod.updatedAt)}
					</span>
					{#if mod.latest}
						{#if compatible}
							<span class="hidden items-center gap-1 @2xl:flex">
								<Icon icon={GameController02Icon} size={12} />
								{compat === "all"
									? m.repo_any_patch()
									: m.repo_patch({ patch: compat })}
							</span>
						{:else}
							<span
								class="text-warning flex items-center gap-1"
								title={m.repo_patch({ patch: compat })}
							>
								<Icon icon={TriangleAlertIcon} size={12} />
								{m.repo_incompatible({ patch: patch ?? "" })}
							</span>
						{/if}
					{/if}
				</div>
			</div>

			<!-- Above the stretched link, so these stay their own controls. -->
			<div class="relative z-10 flex shrink-0 items-center">
				{#if pending}
					<span class="btn btn-sm btn-disabled min-w-28 tabular-nums">
						<span class="loading loading-spinner loading-xs"></span>
						{pendingStatus(pending)}
					</span>
				{:else if queued}
					<span
						class="text-warning flex min-w-28 items-center justify-center gap-1.5 text-sm font-semibold"
						title={m.install_queue_added_message({ name: mod.name })}
					>
						<Icon icon={HourglassIcon} size={15} />
						{m.install_queue_queued()}
					</span>
				{:else if action === "installed" && isRunning}
					<span
						class="text-success flex min-w-28 items-center justify-center gap-1.5 text-sm font-semibold"
						title="v{installedVersion}"
					>
						<Icon icon={CheckIcon} size={16} />
						{m.repo_installed()}
					</span>
				{:else if action === "installed"}
					<!-- Shows its state until hovered or focused, then what a click does. -->
					<button
						class="group btn btn-sm btn-ghost text-success hover:text-error focus-visible:text-error min-w-28"
						onclick={() => onUninstall(mod)}
						title="v{installedVersion}"
						aria-label="{m.repo_uninstall()} {mod.name}"
					>
						<span
							class="flex items-center gap-1.5 group-hover:hidden group-focus-visible:hidden"
						>
							<Icon icon={CheckIcon} size={16} />
							{m.repo_installed()}
						</span>
						<span
							class="hidden items-center gap-1.5 group-hover:flex group-focus-visible:flex"
						>
							<Icon icon={TrashIcon} size={14} />
							{m.repo_uninstall()}
						</span>
					</button>
				{:else if action}
					<!-- A disabled button gets no hover, so the reason sits on a wrapper. -->
					<span title={blockedReason}>
						<button
							class="btn btn-sm btn-primary min-w-28"
							disabled={!!blockedReason}
							onclick={() => onInstall(mod)}
							title={isRunning
								? m.repo_install_queued_hint()
								: action === "update"
									? m.repo_update_available({ version: mod.latest!.version })
									: `v${mod.latest!.version}`}
						>
							<Icon icon={DownloadIcon} size={14} />
							{action === "update" ? m.repo_update() : m.repo_install()}
						</button>
					</span>
				{/if}
			</div>
		</div>
	{/snippet}
</ContextMenu>
