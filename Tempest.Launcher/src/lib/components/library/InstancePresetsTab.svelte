<script lang="ts">
	import {
		CheckIcon,
		CopyIcon,
		PlusIcon,
		SlidersHorizontalIcon,
		TerminalIcon,
		TrashIcon,
	} from "@hugeicons/core-free-icons";
	import ContextMenu, { type ContextMenuItem } from "$lib/components/ui/ContextMenu.svelte";
	import Icon from "$lib/components/ui/Icon.svelte";
	import {
		activePreset,
		applyLaunchPreset,
		launchPresets,
		saveLaunchPresets,
	} from "$lib/core/presets";
	import { m } from "$lib/paraglide/messages";
	import { parseArgs } from "$lib/utils/args";
	import type { Instance, LaunchPreset } from "$lib/types/instance";

	interface Props {
		instance: Instance;
	}

	let { instance }: Props = $props();

	let presets = $derived(launchPresets.value);
	let active = $derived(activePreset(instance));

	// Arguments are edited as raw text: re-parsing on every keystroke would eat the
	// trailing space you need to type the next argument.
	let argsText = $state<Record<string, string>>({});
	let focusId = $state<string | null>(null);
	const seeded = new Set<string>();
	$effect(() => {
		for (const preset of presets) {
			if (seeded.has(preset.id)) continue;
			seeded.add(preset.id);
			argsText[preset.id] = preset.args.join(" ");
		}
	});

	function focusIfNew(node: HTMLInputElement, id: string) {
		if (focusId === id) {
			focusId = null;
			requestAnimationFrame(() => node.focus());
		}
	}

	const update = (id: string, patch: Partial<LaunchPreset>) =>
		saveLaunchPresets(
			presets.map((preset) => (preset.id === id ? { ...preset, ...patch } : preset)),
		);

	export function add() {
		const id = crypto.randomUUID();
		focusId = id;
		saveLaunchPresets([...presets, { id, title: "", args: [] }]);
	}

	function duplicate(preset: LaunchPreset) {
		const idx = presets.findIndex((p) => p.id === preset.id);
		const copy: LaunchPreset = {
			id: crypto.randomUUID(),
			title: preset.title ? `${preset.title} (Copy)` : "",
			args: [...preset.args],
		};
		const next = [...presets];
		next.splice(idx + 1, 0, copy);
		saveLaunchPresets(next);
	}

	const remove = (id: string) => {
		seeded.delete(id);
		delete argsText[id];
		saveLaunchPresets(presets.filter((preset) => preset.id !== id));
	};

	const presetLabel = (preset: LaunchPreset) => preset.title || m.instance_preset_untitled();

	const emptyTiles = [
		{ icon: TerminalIcon, at: "left-0 top-2 -rotate-12" },
		{ icon: CheckIcon, at: "right-0 top-2 rotate-12" },
		{ icon: SlidersHorizontalIcon, at: "left-1/2 top-0 -translate-x-1/2" },
	];

	const menuItemsFor = (preset: LaunchPreset, selected: boolean): ContextMenuItem[] => [
		{
			label: selected ? m.instance_preset_active() : m.instance_preset_use(),
			icon: CheckIcon,
			disabled: selected,
			onselect: () => applyLaunchPreset(instance, preset),
		},
		{
			label: m.instancemenu_duplicate(),
			icon: CopyIcon,
			onselect: () => duplicate(preset),
		},
		{ type: "separator" },
		{
			label: m.common_delete(),
			icon: TrashIcon,
			danger: true,
			onselect: () => remove(preset.id),
		},
	];
</script>

<div class="min-h-0 flex-1 [scrollbar-gutter:stable] overflow-x-hidden overflow-y-auto">
	<div class="px-4 pt-3 pb-6">
		{#if presets.length === 0}
			<div class="flex flex-col items-center px-6 py-14 text-center">
				<div class="relative mb-6 h-16 w-36" aria-hidden="true">
					{#each emptyTiles as tile, i (i)}
						<div
							class="bg-base-200 border-base-content/10 text-base-content/50 absolute flex size-14 items-center justify-center rounded-2xl border shadow-lg shadow-black/20 {tile.at}"
						>
							<Icon icon={tile.icon} size={24} />
						</div>
					{/each}
				</div>
				<h2 class="text-xl font-bold">{m.instance_preset_empty()}</h2>
				<p class="text-base-content/60 mt-1 max-w-md text-sm">
					{m.instance_presets_hint()}
				</p>
				<div class="mt-5 flex gap-2">
					<button type="button" class="btn btn-primary btn-sm" onclick={add}>
						<Icon icon={PlusIcon} size={14} />
						{m.instance_preset_add()}
					</button>
				</div>
			</div>
		{:else}
			<div
				data-panel
				class="bg-base-200 border-base-300 rounded-box divide-base-300 divide-y overflow-hidden border"
			>
				{#each presets as preset (preset.id)}
					{@const selected = active?.id === preset.id}
					{@const label = presetLabel(preset)}
					<ContextMenu items={menuItemsFor(preset, selected)} {label}>
						{#snippet children(menuProps)}
							<section
								{...menuProps}
								class="hover:bg-base-300/25 flex flex-col gap-2 px-4 py-3 transition-colors"
								aria-label={label}
							>
								<div class="flex items-center gap-2">
									<input
										type="radio"
										name={`preset-${instance.id}`}
										class="radio radio-primary shrink-0"
										checked={selected}
										onclick={() => applyLaunchPreset(instance, preset)}
										title={selected
											? m.instance_preset_active()
											: m.instance_preset_use()}
										aria-label="{selected
											? m.instance_preset_active()
											: m.instance_preset_use()} {label}"
									/>
									<input
										id={`preset-title-${preset.id}`}
										type="text"
										class="input input-sm input-ghost hover:bg-base-300/50 focus:bg-base-100 focus:border-base-300 min-w-0 flex-1 text-sm font-bold"
										placeholder={m.instance_preset_untitled()}
										aria-label={m.instance_preset_title_placeholder()}
										value={preset.title}
										use:focusIfNew={preset.id}
										oninput={(event) =>
											update(preset.id, {
												title: event.currentTarget.value,
											})}
									/>
									<div class="flex shrink-0 items-center gap-1">
										<button
											type="button"
											class="btn btn-sm btn-square btn-ghost"
											onclick={() => duplicate(preset)}
											title={m.instancemenu_duplicate()}
											aria-label="{m.instancemenu_duplicate()} {label}"
										>
											<Icon icon={CopyIcon} size={14} />
										</button>
										<button
											type="button"
											class="btn btn-sm btn-square btn-ghost hover:text-error"
											onclick={() => remove(preset.id)}
											title={m.common_delete()}
											aria-label="{m.common_delete()} {label}"
										>
											<Icon icon={TrashIcon} size={14} />
										</button>
									</div>
								</div>

								<input
									id={`preset-args-${preset.id}`}
									type="text"
									class="input input-sm bg-base-100/70 focus:bg-base-100 w-full font-mono text-sm"
									placeholder={m.instance_space_separated()}
									aria-label={m.instance_launch_arguments()}
									spellcheck="false"
									autocomplete="off"
									value={argsText[preset.id] ?? ""}
									oninput={(event) =>
										(argsText[preset.id] = event.currentTarget.value)}
									onchange={(event) =>
										update(preset.id, {
											args: parseArgs(event.currentTarget.value),
										})}
									onblur={(event) =>
										update(preset.id, {
											args: parseArgs(event.currentTarget.value),
										})}
								/>
							</section>
						{/snippet}
					</ContextMenu>
				{/each}
			</div>
			<p class="text-base-content/40 mt-2 text-center text-xs">
				{m.instance_presets_hint()}
			</p>
		{/if}
	</div>
</div>
