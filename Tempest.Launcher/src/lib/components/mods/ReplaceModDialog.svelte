<script lang="ts">
	import {
		ChevronDownIcon,
		ChevronRightIcon,
		CodeXmlIcon,
		CpuIcon,
		FileBoxIcon,
		FileIcon,
		FileTextIcon,
		LayersIcon,
	} from "@hugeicons/core-free-icons";
	import Icon, { type IconData } from "$lib/components/ui/Icon.svelte";
	import Modal from "$lib/components/ui/Modal.svelte";
	import { createModMetaLookup } from "$lib/mods/modIcons.svelte";
	import { m } from "$lib/paraglide/messages";
	import ModAvatar from "./ModAvatar.svelte";

	type Choice = "cancel" | "replace" | "priority-new" | "priority-existing";

	interface Props {
		open: boolean;
		modName: string;
		newModName?: string;
		conflictingMods?: Array<{
			ModId: string;
			ModName: string;
			ModVersion?: string;
			ConflictingFiles: string[];
			IsSameMod?: boolean;
			Incompatible?: boolean;
		}>;
		/** The new mod is installed already and being turned on */
		enabling?: boolean;
		/** V3 priority mode: keep both mods installed and pick which one wins */
		supportsPriority?: boolean;
		gamePath?: string;
		newModId?: string;
		newModVersion?: string;
		newModAuthor?: string;
		newModIcon?: string | null;
		onconfirm: (choice: Choice) => void;
		oncancel: () => void;
	}

	let {
		open = $bindable(false),
		modName,
		newModName,
		conflictingMods = [],
		enabling = false,
		supportsPriority = false,
		gamePath,
		newModId,
		newModVersion,
		newModAuthor,
		newModIcon,
		onconfirm,
		oncancel,
	}: Props = $props();

	let displayNew = $derived(newModName && newModName.length > 0 ? newModName : modName);
	let hasDetailedConflicts = $derived(conflictingMods.length > 0);
	let singleConflict = $derived(conflictingMods.length === 1 ? conflictingMods[0] : null);
	let isSameModConflict = $derived(conflictingMods.some((c) => c.IsSameMod === true));

	function splitPath(fullPath: string): {
		file: string;
		dir: string;
		ext: string;
		icon: IconData;
	} {
		const normalized = fullPath.replaceAll("\\", "/");
		const idx = normalized.lastIndexOf("/");
		const file = idx >= 0 ? normalized.slice(idx + 1) : normalized;
		const dir = idx >= 0 ? normalized.slice(0, idx) : "";
		const dotIdx = file.lastIndexOf(".");
		const ext = dotIdx >= 0 ? file.slice(dotIdx + 1).toLowerCase() : "";
		let icon: IconData = FileIcon;
		if (ext === "upk" || ext === "pck") icon = FileBoxIcon;
		else if (ext === "lua") icon = CodeXmlIcon;
		else if (ext === "dll") icon = CpuIcon;
		else if (ext === "ini" || ext === "toml" || ext === "cfg") icon = FileTextIcon;
		return { file, dir, ext: ext.length > 0 ? ext : "file", icon };
	}

	const fileEntries = $derived.by(() => {
		const map = new Map<
			string,
			{ path: string; owners: string[]; info: ReturnType<typeof splitPath> }
		>();
		for (const cm of conflictingMods) {
			for (const path of new Set(cm.ConflictingFiles)) {
				const existing = map.get(path);
				if (existing) {
					if (!existing.owners.includes(cm.ModName)) {
						existing.owners.push(cm.ModName);
					}
				} else {
					map.set(path, {
						path,
						owners: [cm.ModName],
						info: splitPath(path),
					});
				}
			}
		}
		return [...map.values()];
	});

	let fileCount = $derived(fileEntries.length);

	// Said by the mods themselves, not found by comparing files.
	let incompatible = $derived(hasDetailedConflicts && fileCount === 0 && !isSameModConflict);
	let pickPriority = $derived(
		supportsPriority &&
			hasDetailedConflicts &&
			!isSameModConflict &&
			!incompatible &&
			!enabling,
	);

	const subtitle = $derived.by(() => {
		if (!hasDetailedConflicts) return m.conflict_mod_message({ name: modName });
		if (isSameModConflict) return m.conflict_same_mod_subtitle();
		if (incompatible) return m.conflict_incompatible_subtitle();
		if (pickPriority) return m.conflict_priority_subtitle();
		return m.conflict_header_subtitle();
	});

	const lookup = createModMetaLookup(
		() => gamePath ?? "",
		() => [newModId, ...conflictingMods.map((c) => c.ModId)].filter((id): id is string => !!id),
		() => open,
	);

	const incomingIcon = $derived(lookup.iconOf(newModId, newModIcon));
	const incomingAuthor = $derived(lookup.authorOf(newModId, newModAuthor));

	const existingIcon = $derived(
		singleConflict
			? lookup.iconOf(singleConflict.ModId)
			: !hasDetailedConflicts
				? lookup.iconOf(newModId)
				: null,
	);
	const existingAuthor = $derived(singleConflict ? lookup.authorOf(singleConflict.ModId) : null);
	const existingTitle = $derived(
		singleConflict
			? singleConflict.ModName
			: hasDetailedConflicts
				? m.conflict_mods_count({ count: conflictingMods.length })
				: modName,
	);
	const existingNamesSummary = $derived(conflictingMods.map((c) => c.ModName).join(", "));

	const incomingHint = $derived(
		pickPriority
			? m.conflict_priority_new_hint()
			: enabling
				? m.conflict_choose_enable_incoming()
				: isSameModConflict
					? m.conflict_choose_install_version()
					: m.conflict_choose_use_incoming(),
	);
	const existingHint = $derived(
		pickPriority
			? m.conflict_priority_existing_hint()
			: enabling
				? m.conflict_choose_keep_current()
				: m.conflict_choose_keep_installed(),
	);

	let filesExpanded = $state(false);
	$effect(() => {
		if (open) {
			filesExpanded = fileCount > 0 && fileCount <= 6;
		}
	});

	function handleConfirm(choice: Choice) {
		onconfirm(choice);
		open = false;
	}

	function handleCancel() {
		oncancel();
		open = false;
	}
</script>

<Modal
	bind:open
	title={m.conflict_mod_title()}
	description={subtitle}
	class={hasDetailedConflicts ? "max-w-2xl" : "max-w-lg"}
	onclose={handleCancel}
>
	<div class="space-y-4">
		<!-- Stacked clickable choice cards -->
		<div class="flex flex-col gap-3">
			<!-- Incoming / Enabling mod choice -->
			<div class="space-y-1.5">
				<p class="text-base-content/55 px-0.5 text-xs font-medium">
					{enabling ? m.conflict_label_enabling() : m.conflict_label_incoming()}
				</p>
				<button
					type="button"
					data-panel
					class="bg-base-200 border-base-300 hover:border-primary hover:bg-primary/6 focus-visible:outline-primary rounded-box group flex w-full cursor-pointer items-center gap-3.5 border p-3.5 text-left transition-colors focus-visible:outline-2 focus-visible:outline-offset-2"
					onclick={() => handleConfirm(pickPriority ? "priority-new" : "replace")}
				>
					<ModAvatar src={incomingIcon} size={44} tone="primary" />
					<div class="min-w-0 flex-1">
						<div class="flex flex-wrap items-center gap-2">
							<span class="truncate text-sm font-bold" title={displayNew}>
								{displayNew}
							</span>
							{#if newModVersion}
								<span class="text-base-content/55 font-mono text-xs">
									v{newModVersion}
								</span>
							{/if}
						</div>
						<p class="text-base-content/65 mt-0.5 truncate text-xs">
							{#if incomingAuthor}
								<span>by {incomingAuthor}</span>
								<span class="mx-1.5 opacity-50">·</span>
							{/if}
							<span class="text-base-content/75 font-medium">{incomingHint}</span>
						</p>
					</div>
					<Icon
						icon={ChevronRightIcon}
						size={16}
						class="text-base-content/45 group-hover:text-primary shrink-0 transition-transform group-hover:translate-x-0.5"
					/>
				</button>
			</div>

			<!-- Existing installed mod(s) choice -->
			<div class="space-y-1.5">
				<p class="text-base-content/55 px-0.5 text-xs font-medium">
					{enabling ? m.conflict_label_current() : m.conflict_label_installed()}
				</p>
				<button
					type="button"
					data-panel
					class="bg-base-200 border-base-300 hover:border-primary hover:bg-primary/6 focus-visible:outline-primary rounded-box group flex w-full cursor-pointer items-center gap-3.5 border p-3.5 text-left transition-colors focus-visible:outline-2 focus-visible:outline-offset-2"
					onclick={() =>
						pickPriority ? handleConfirm("priority-existing") : handleCancel()}
				>
					<ModAvatar
						src={existingIcon}
						size={44}
						fallbackIcon={conflictingMods.length > 1 ? LayersIcon : undefined}
					/>
					<div class="min-w-0 flex-1">
						<div class="flex flex-wrap items-center gap-2">
							<span class="truncate text-sm font-bold" title={existingTitle}>
								{existingTitle}
							</span>
							{#if singleConflict?.ModVersion}
								<span class="text-base-content/55 font-mono text-xs">
									v{singleConflict.ModVersion}
								</span>
							{/if}
						</div>
						<p
							class="text-base-content/65 mt-0.5 truncate text-xs"
							title={conflictingMods.length > 1 ? existingNamesSummary : undefined}
						>
							{#if existingAuthor}
								<span>by {existingAuthor}</span>
								<span class="mx-1.5 opacity-50">·</span>
							{:else if conflictingMods.length > 1}
								<span>{existingNamesSummary}</span>
								<span class="mx-1.5 opacity-50">·</span>
							{/if}
							<span class="text-base-content/75 font-medium">{existingHint}</span>
						</p>
					</div>
					<Icon
						icon={ChevronRightIcon}
						size={16}
						class="text-base-content/45 group-hover:text-primary shrink-0 transition-transform group-hover:translate-x-0.5"
					/>
				</button>
			</div>
		</div>

		<!-- Multi-mod breakdown when more than one installed mod conflicts -->
		{#if conflictingMods.length > 1}
			<ul
				data-panel
				class="bg-base-200 border-base-300 rounded-box divide-base-300/70 divide-y border"
			>
				{#each conflictingMods as cm (cm.ModId)}
					{@const author = lookup.authorOf(cm.ModId)}
					{@const count = new Set(cm.ConflictingFiles).size}
					<li class="flex items-center gap-3 px-3.5 py-2.5">
						<ModAvatar src={lookup.iconOf(cm.ModId)} size={32} />
						<div class="min-w-0 flex-1">
							<div class="flex flex-wrap items-center gap-2">
								<span class="truncate text-sm font-semibold" title={cm.ModName}>
									{cm.ModName}
								</span>
								{#if cm.ModVersion}
									<span class="text-base-content/55 font-mono text-xs">
										v{cm.ModVersion}
									</span>
								{/if}
							</div>
							{#if author}
								<p class="text-base-content/60 truncate text-xs">by {author}</p>
							{/if}
						</div>
						{#if count === 0}
							<span class="badge badge-error badge-soft badge-sm shrink-0">
								{m.conflict_row_incompatible()}
							</span>
						{:else}
							<span
								class="badge badge-warning badge-soft badge-sm shrink-0 tabular-nums"
							>
								{m.conflict_row_overlapping_files({ count })}
							</span>
						{/if}
					</li>
				{/each}
			</ul>
		{/if}

		<!-- Single clean collapsible overlapping-files panel -->
		{#if fileCount > 0}
			<section
				data-panel
				class="bg-base-200 border-base-300 rounded-box overflow-hidden border"
			>
				<button
					type="button"
					class="hover:bg-base-300/50 flex w-full cursor-pointer items-center justify-between gap-3 px-3.5 py-2.5 text-left transition-colors"
					onclick={() => (filesExpanded = !filesExpanded)}
				>
					<span class="text-sm font-semibold tabular-nums">
						{m.conflict_row_overlapping_files({ count: fileCount })}
					</span>
					<Icon
						icon={ChevronDownIcon}
						size={16}
						class={[
							"text-base-content/60 shrink-0 transition-transform",
							filesExpanded && "rotate-180",
						]}
					/>
				</button>

				{#if filesExpanded}
					<div class="border-base-300/80 border-t px-3 py-2.5">
						<ul class="flex max-h-48 flex-col gap-1 overflow-y-auto pr-0.5">
							{#each fileEntries as entry (entry.path)}
								<li
									class="bg-base-100/70 border-base-300/80 flex items-center gap-2.5 rounded-lg border px-2.5 py-1.5"
									title={entry.path}
								>
									<Icon
										icon={entry.info.icon}
										size={14}
										class="text-warning shrink-0"
									/>
									<div class="min-w-0 flex-1">
										<p class="truncate font-mono text-xs font-semibold">
											{entry.info.file}
										</p>
										{#if entry.info.dir}
											<p
												class="text-base-content/50 truncate font-mono text-[11px]"
											>
												{entry.info.dir}
											</p>
										{/if}
									</div>
									{#if conflictingMods.length > 1}
										<div class="flex shrink-0 flex-wrap justify-end gap-1">
											{#each entry.owners as owner (owner)}
												<span
													class="badge badge-neutral badge-soft badge-xs max-w-28 truncate"
													title={owner}
												>
													{owner}
												</span>
											{/each}
										</div>
									{/if}
									<span
										class="badge badge-ghost badge-xs shrink-0 font-mono uppercase"
									>
										{entry.info.ext}
									</span>
								</li>
							{/each}
						</ul>
					</div>
				{/if}
			</section>
		{/if}
	</div>

	{#snippet actions()}
		<button type="button" class="btn btn-ghost btn-sm" onclick={handleCancel}>
			{m.common_cancel()}
		</button>
	{/snippet}
</Modal>
