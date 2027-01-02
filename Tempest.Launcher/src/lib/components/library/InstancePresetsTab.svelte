<script lang="ts">
	import {
		CheckIcon,
		PlusIcon,
		SlidersHorizontalIcon,
		TrashIcon,
	} from "@hugeicons/core-free-icons";
	import ContextMenu from "$lib/components/ui/ContextMenu.svelte";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import Icon from "$lib/components/ui/Icon.svelte";
	import Panel from "$lib/components/ui/Panel.svelte";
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
	const seeded = new Set<string>();
	$effect(() => {
		for (const preset of presets) {
			if (seeded.has(preset.id)) continue;
			seeded.add(preset.id);
			argsText[preset.id] = preset.args.join(" ");
		}
	});

	const update = (id: string, patch: Partial<LaunchPreset>) =>
		saveLaunchPresets(
			presets.map((preset) => (preset.id === id ? { ...preset, ...patch } : preset)),
		);

	const add = () =>
		saveLaunchPresets([...presets, { id: crypto.randomUUID(), title: "", args: [] }]);

	const remove = (id: string) => saveLaunchPresets(presets.filter((preset) => preset.id !== id));
</script>

<div class="min-h-0 flex-1 overflow-y-auto">
	<div class="mx-auto w-full max-w-6xl px-4 py-6">
		<Panel title={m.instance_presets()} icon={SlidersHorizontalIcon} class="min-w-0">
			{#snippet aside()}
				{#if presets.length > 0}
					<button type="button" class="btn btn-ghost btn-xs" onclick={add}>
						<Icon icon={PlusIcon} size={12} />
						{m.instance_preset_add()}
					</button>
				{/if}
			{/snippet}

			{#if presets.length > 0}
				<div class="flex flex-col gap-3">
					{#each presets as preset (preset.id)}
						{@const selected = active?.id === preset.id}
						<ContextMenu
							label={preset.title || m.instance_preset_untitled()}
							items={[
								{
									label: selected
										? m.instance_preset_active()
										: m.instance_preset_use(),
									icon: CheckIcon,
									disabled: selected,
									onselect: () => applyLaunchPreset(instance, preset),
								},
								{ type: "separator" },
								{
									label: m.common_delete(),
									icon: TrashIcon,
									danger: true,
									onselect: () => remove(preset.id),
								},
							]}
						>
							{#snippet children(menuProps)}
								<section
									{...menuProps}
									class="bg-base-100 rounded-field border-base-300 border p-3"
									aria-label={preset.title || m.instance_preset_untitled()}
								>
									<div class="flex flex-wrap items-end gap-3">
										<label
											class="flex min-w-48 flex-1 flex-col gap-1"
											for={`preset-title-${preset.id}`}
										>
											<span
												class="text-base-content/60 flex items-center gap-2 text-xs"
											>
												{m.instance_preset_title_placeholder()}
												{#if selected}
													<span
														class="badge badge-success badge-soft badge-xs"
														>{m.instance_preset_active()}</span
													>
												{/if}
											</span>
											<input
												id={`preset-title-${preset.id}`}
												type="text"
												class="input input-sm w-full font-medium"
												placeholder={m.instance_preset_untitled()}
												value={preset.title}
												oninput={(event) =>
													update(preset.id, {
														title: event.currentTarget.value,
													})}
											/>
										</label>
										<div class="flex shrink-0 items-center gap-2">
											<button
												type="button"
												class="btn btn-sm"
												class:btn-success={selected}
												class:btn-soft={selected}
												aria-pressed={selected}
												onclick={() => applyLaunchPreset(instance, preset)}
											>
												<Icon icon={CheckIcon} size={14} />
												{selected
													? m.instance_preset_active()
													: m.instance_preset_use()}
											</button>
											<button
												type="button"
												class="btn btn-ghost btn-sm text-error"
												onclick={() => remove(preset.id)}
											>
												<Icon icon={TrashIcon} size={14} />
												{m.common_delete()}
											</button>
										</div>
									</div>

									<label
										class="mt-3 flex flex-col gap-1"
										for={`preset-args-${preset.id}`}
									>
										<span class="text-base-content/60 text-xs"
											>{m.instance_launch_arguments()}</span
										>
										<input
											id={`preset-args-${preset.id}`}
											type="text"
											class="input input-sm w-full font-mono text-sm"
											placeholder={m.instance_launch_arguments()}
											spellcheck="false"
											value={argsText[preset.id] ?? ""}
											oninput={(event) =>
												(argsText[preset.id] = event.currentTarget.value)}
											onchange={(event) =>
												update(preset.id, {
													args: parseArgs(event.currentTarget.value),
												})}
										/>
									</label>
								</section>
							{/snippet}
						</ContextMenu>
					{/each}
				</div>
			{:else}
				<EmptyState
					title={m.instance_preset_empty()}
					description={m.instance_presets_hint()}
				>
					{#snippet icon()}
						<Icon icon={SlidersHorizontalIcon} size={48} />
					{/snippet}
					{#snippet actions()}
						<button type="button" class="btn btn-sm mt-2" onclick={add}>
							<Icon icon={PlusIcon} size={14} />
							{m.instance_preset_add()}
						</button>
					{/snippet}
				</EmptyState>
			{/if}
		</Panel>
	</div>
</div>
