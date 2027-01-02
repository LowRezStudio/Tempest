<script lang="ts">
	import { ChevronDownIcon, RotateCcwIcon, ZapIcon } from "@hugeicons/core-free-icons";
	import Icon from "$lib/components/ui/Icon.svelte";
	import SwitchRow from "$lib/components/ui/SwitchRow.svelte";
	import { FASTSTART_PATCHES, type FastStartPatch } from "$lib/core/faststart";
	import { m } from "$lib/paraglide/messages";
	import {
		fastStartup,
		fastStartupDisabled,
		fastStartupExperimental,
	} from "$lib/stores/settings.svelte";

	const descriptions: Record<FastStartPatch, () => string> = {
		sleeps: m.settings_fast_startup_patch_sleeps,
		login_frames: m.settings_fast_startup_patch_login_frames,
		scenes: m.settings_fast_startup_patch_scenes,
		discovery: m.settings_fast_startup_patch_discovery,
		browser_trust: m.settings_fast_startup_patch_browser_trust,
		rand: m.settings_fast_startup_patch_rand,
		file_size: m.settings_fast_startup_patch_file_size,
		packages: m.settings_fast_startup_patch_packages,
		chunks: m.settings_fast_startup_patch_chunks,
		inflate: m.settings_fast_startup_patch_inflate,
		graphics: m.settings_fast_startup_patch_graphics,
		opens: m.settings_fast_startup_patch_opens,
		listing: m.settings_fast_startup_patch_listing,
		sounds: m.settings_fast_startup_patch_sounds,
		crc: m.settings_fast_startup_patch_crc,
		byte_arrays: m.settings_fast_startup_patch_byte_arrays,
	};

	const isExperimental = (name: string) =>
		FASTSTART_PATCHES.some((patch) => patch.name === name && "experimental" in patch);
	const isOn = (name: string) =>
		isExperimental(name)
			? fastStartupExperimental.value.includes(name)
			: !fastStartupDisabled.value.includes(name);

	function toggle(name: string, on: boolean) {
		if (isExperimental(name)) {
			const others = fastStartupExperimental.value.filter((item) => item !== name);
			fastStartupExperimental.value = on ? [...others, name] : others;
			return;
		}
		const rest = fastStartupDisabled.value.filter((item) => item !== name);
		fastStartupDisabled.value = on ? rest : [...rest, name];
	}

	const offCount = $derived(
		FASTSTART_PATCHES.filter((patch) => !isExperimental(patch.name) && !isOn(patch.name))
			.length,
	);
</script>

<div class="flex flex-col gap-3">
	<SwitchRow
		bind:checked={fastStartup.value}
		icon={ZapIcon}
		title={m.settings_fast_startup()}
		hint={m.settings_fast_startup_hint()}
	/>
	<details class="group bg-base-100 border-base-300 rounded-field border">
		<summary
			class="text-base-content/70 hover:text-base-content flex cursor-pointer list-none items-center gap-2 px-3 py-2 text-sm [&::-webkit-details-marker]:hidden"
		>
			{m.settings_fast_startup_patches()}
			{#if offCount > 0}
				<span class="badge badge-sm badge-warning badge-soft"
					>{m.settings_fast_startup_patches_off({ count: offCount })}</span
				>
			{/if}
			<Icon
				icon={ChevronDownIcon}
				size={14}
				class="ml-auto opacity-60 transition-transform group-open:rotate-180"
			/>
		</summary>
		<div class="border-base-300 flex flex-col gap-2 border-t p-3">
			<div class="flex items-start gap-2">
				<p class="text-base-content/60 flex-1 text-xs">
					{m.settings_fast_startup_patches_hint()}
				</p>
				<button
					type="button"
					class="btn btn-ghost btn-xs shrink-0"
					disabled={fastStartupDisabled.value.length === 0 &&
						fastStartupExperimental.value.length === 0}
					onclick={() => {
						fastStartupDisabled.value = [];
						fastStartupExperimental.value = [];
					}}
				>
					<Icon icon={RotateCcwIcon} size={12} />
					{m.common_reset()}
				</button>
			</div>
			<ul class="flex flex-col gap-1">
				{#each FASTSTART_PATCHES as patch (patch.name)}
					{@const needs = "needs" in patch ? patch.needs : undefined}
					{@const blocked = !fastStartup.value || (!!needs && !isOn(needs))}
					<li class={needs ? "ml-6" : ""}>
						<label
							class={[
								"flex items-start gap-2 rounded px-1 py-1",
								blocked ? "opacity-60" : "hover:bg-base-200 cursor-pointer",
							]}
						>
							<input
								type="checkbox"
								class="checkbox checkbox-sm checkbox-primary mt-0.5 shrink-0"
								checked={isOn(patch.name)}
								disabled={blocked}
								onchange={(event) =>
									toggle(patch.name, event.currentTarget.checked)}
							/>
							<span class="min-w-0">
								<span class="flex items-center gap-2 font-mono text-xs">
									{patch.name}
									{#if isExperimental(patch.name)}
										<span
											class="badge badge-xs badge-warning badge-soft font-sans"
											>{m.settings_fast_startup_experimental()}</span
										>
									{/if}
								</span>
								<span class="text-base-content/60 block text-xs"
									>{descriptions[patch.name]()}</span
								>
							</span>
						</label>
					</li>
				{/each}
			</ul>
		</div>
	</details>
</div>
