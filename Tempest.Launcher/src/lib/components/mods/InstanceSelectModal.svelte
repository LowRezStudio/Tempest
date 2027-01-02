<script lang="ts">
	import {
		ChevronRightIcon,
		FolderOpenIcon,
		LayersIcon,
		PackageXIcon,
		TriangleAlertIcon,
	} from "@hugeicons/core-free-icons";
	import Icon from "$lib/components/ui/Icon.svelte";
	import Modal from "$lib/components/ui/Modal.svelte";
	import PaladinsIcon from "$lib/components/ui/PaladinsIcon.svelte";
	import { m } from "$lib/paraglide/messages";
	import { preparedInstances } from "$lib/stores/instance.svelte";
	import { processesList } from "$lib/stores/processes.svelte";
	import { getContrastColor, getInstanceColor } from "$lib/utils/color";
	import { gameFolderOf } from "$lib/utils/gameFolder";
	import { isCompatible } from "$lib/utils/version";
	import { patchBannerOf, patchSummary } from "$lib/utils/versions";
	import type { RepoCompat } from "$lib/queries/repo";
	import type { Instance } from "$lib/types/instance";

	interface Props {
		open: boolean;
		onselect: (instance: Instance) => void;
		oncancel: () => void;
		/** Lists instances on these patches first and marks the others. */
		compat?: RepoCompat | null;
		hint?: string;
	}

	let { open = $bindable(false), onselect, oncancel, compat, hint }: Props = $props();

	const fits = (inst: Instance) => !compat || isCompatible(compat, inst.version);

	let instances = $derived(
		[...preparedInstances.value].sort((a, b) => Number(fits(b)) - Number(fits(a))),
	);
	const runningIds = $derived(new Set(processesList.value.map((p) => p.instance.id)));

	let failedBanners = $state<Record<string, boolean>>({});

	function handleSelect(inst: Instance) {
		onselect(inst);
		open = false;
	}

	function handleCancel() {
		open = false;
		oncancel();
	}
</script>

<Modal
	bind:open
	title={m.select_instance_title()}
	icon={LayersIcon}
	description={hint ?? m.select_instance_hint()}
	class="max-w-lg"
	onclose={oncancel}
>
	{#if instances.length === 0}
		<div
			data-panel
			class="bg-base-200 border-base-300 rounded-box flex flex-col items-center gap-2 border px-6 py-8 text-center"
		>
			<span
				class="bg-base-300 text-base-content/50 flex size-11 items-center justify-center rounded-full"
			>
				<Icon icon={PackageXIcon} size={20} />
			</span>
			<p class="text-base-content/70 max-w-xs text-sm">{m.select_instance_no_instances()}</p>
		</div>
	{:else}
		<div class="flex max-h-[26rem] flex-col gap-2 overflow-y-auto pr-1">
			{#each instances as inst (inst.id)}
				{@const ok = fits(inst)}
				{@const running = runningIds.has(inst.id)}
				{@const color = getInstanceColor(inst)}
				{@const contrast = getContrastColor(color)}
				{@const banner = patchBannerOf(inst.version)}
				<button
					type="button"
					data-panel
					class={[
						"rounded-box border-base-300 bg-base-200 hover:border-primary/60 focus-visible:outline-primary group relative isolate flex w-full shrink-0 cursor-pointer items-center gap-3 overflow-hidden border px-4 py-3 text-left transition-[border-color,opacity] duration-150 focus-visible:outline-2 focus-visible:outline-offset-2",
						!ok && "opacity-60 hover:opacity-85",
					]}
					onclick={() => handleSelect(inst)}
				>
					{#if banner && !failedBanners[banner]}
						<img
							src={banner}
							alt=""
							draggable="false"
							decoding="async"
							onerror={() => (failedBanners[banner] = true)}
							class="pointer-events-none absolute inset-0 -z-10 size-full object-cover transition-transform duration-500 select-none group-hover:scale-[1.04]"
						/>
					{:else}
						<div
							class="pointer-events-none absolute inset-0 -z-10 flex items-center justify-end pr-6 opacity-20"
							style="background-color: {color};"
						>
							<PaladinsIcon size={44} color={contrast} />
						</div>
					{/if}
					<div
						class="from-base-200 via-base-200/85 to-base-200/25 pointer-events-none absolute inset-0 -z-10 bg-linear-to-r from-20% via-60%"
					></div>

					<div class="min-w-0 flex-1">
						<div class="flex min-w-0 items-center gap-2">
							{#if inst.version}
								<span
									class="rounded-field shrink-0 px-1.5 py-0.5 text-[11px] leading-4 font-bold tabular-nums shadow-xs"
									style="background-color: {color}; color: {contrast};"
								>
									{inst.version}
								</span>
							{/if}
							<span
								class="truncate text-sm font-bold tracking-tight group-hover:underline"
							>
								{inst.label}
							</span>
							{#if running}
								<span class="badge badge-success badge-soft badge-xs shrink-0">
									{m.library_badge_running()}
								</span>
							{/if}
							{#if !ok}
								<span
									class="badge badge-warning badge-soft badge-xs shrink-0 gap-1"
								>
									<Icon icon={TriangleAlertIcon} size={10} />
									{m.repo_incompatible({ patch: inst.version ?? "" })}
								</span>
							{/if}
						</div>
						<p class="text-base-content/70 mt-0.5 truncate text-xs">
							{patchSummary(inst)}
						</p>
						<p
							class="text-base-content/55 mt-1 flex min-w-0 items-center gap-1 text-[11px]"
						>
							<Icon icon={FolderOpenIcon} size={11} class="shrink-0" />
							<span class="truncate">{gameFolderOf(inst.path)}</span>
						</p>
					</div>

					<Icon
						icon={ChevronRightIcon}
						size={16}
						class="text-base-content/45 group-hover:text-primary shrink-0 transition-transform group-hover:translate-x-0.5"
					/>
				</button>
			{/each}
		</div>
	{/if}

	{#snippet actions()}
		<button type="button" class="btn btn-ghost btn-sm" onclick={handleCancel}>
			{m.common_cancel()}
		</button>
	{/snippet}
</Modal>
