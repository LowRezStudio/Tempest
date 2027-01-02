<script lang="ts">
	import {
		ArrowDownAZIcon,
		CheckIcon,
		ChevronDownIcon,
		ClockIcon,
		DownloadIcon,
		SparklesIcon,
	} from "@hugeicons/core-free-icons";
	import { DropdownMenu } from "bits-ui";
	import Icon, { type IconData } from "$lib/components/ui/Icon.svelte";
	import { sorts } from "$lib/mods/browse.svelte";
	import { m } from "$lib/paraglide/messages";
	import { prefetchRepoCatalogSort } from "$lib/queries/repo";
	import type { RepoSort } from "$lib/queries/repo";

	let { value = $bindable() }: { value: RepoSort } = $props();

	let open = $state(false);

	const look: Record<RepoSort, { icon: IconData; label: () => string; hint: () => string }> = {
		downloads: {
			icon: DownloadIcon,
			label: m.repo_sort_downloads,
			hint: m.repo_sort_downloads_hint,
		},
		updated: {
			icon: ClockIcon,
			label: m.repo_sort_updated,
			hint: m.repo_sort_updated_hint,
		},
		created: {
			icon: SparklesIcon,
			label: m.repo_sort_created,
			hint: m.repo_sort_created_hint,
		},
		name: { icon: ArrowDownAZIcon, label: m.repo_sort_name, hint: m.repo_sort_name_hint },
	};
	const currentIcon = $derived(look[value].icon);
</script>

<DropdownMenu.Root bind:open>
	<DropdownMenu.Trigger
		class="btn btn-sm shrink-0 flex-nowrap gap-1.5 font-normal {open ? 'btn-active' : ''}"
		aria-label={m.repo_sort_by()}
	>
		<Icon icon={currentIcon} size={14} class="opacity-70" />
		{look[value].label()}
		<Icon
			icon={ChevronDownIcon}
			size={14}
			class="opacity-60 transition-transform {open ? 'rotate-180' : ''}"
		/>
	</DropdownMenu.Trigger>
	<DropdownMenu.Portal>
		<DropdownMenu.Content
			data-popover-menu
			class="bg-base-200 border-base-300 rounded-box popover-animate z-50 flex w-64 flex-col gap-0.5 border p-1.5 shadow-xl outline-none"
			align="end"
			sideOffset={4}
		>
			<span class="text-base-content/50 px-2 pt-1 pb-1.5 text-xs font-semibold">
				{m.repo_sort_by()}
			</span>
			<DropdownMenu.RadioGroup bind:value={() => value, (v) => (value = v as RepoSort)}>
				{#each sorts as sort (sort)}
					<DropdownMenu.RadioItem
						value={sort}
						class="rounded-field data-highlighted:bg-base-300 flex cursor-pointer items-start gap-2.5 px-2 py-1.5 text-sm outline-none"
						onpointerenter={() => prefetchRepoCatalogSort(sort)}
						onfocus={() => prefetchRepoCatalogSort(sort)}
					>
						{#snippet children({ checked })}
							<Icon
								icon={look[sort].icon}
								size={14}
								class="mt-0.5 shrink-0 opacity-70"
							/>
							<span class="flex min-w-0 flex-1 flex-col">
								<span class:font-semibold={checked}>{look[sort].label()}</span>
								<span class="text-base-content/60 text-xs">{look[sort].hint()}</span
								>
							</span>
							{#if checked}
								<Icon
									icon={CheckIcon}
									size={14}
									class="text-primary mt-0.5 shrink-0"
								/>
							{/if}
						{/snippet}
					</DropdownMenu.RadioItem>
				{/each}
			</DropdownMenu.RadioGroup>
		</DropdownMenu.Content>
	</DropdownMenu.Portal>
</DropdownMenu.Root>
