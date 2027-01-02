<script lang="ts">
	import { CheckIcon } from "@hugeicons/core-free-icons";
	import Icon from "$lib/components/ui/Icon.svelte";
	import { m } from "$lib/paraglide/messages";
	import { getContrastColor } from "$lib/utils/color";

	let { value = $bindable() }: { value: string } = $props();

	const colorPresets = [
		"#ef4444",
		"#f97316",
		"#f59e0b",
		"#10b981",
		"#06b6d4",
		"#3b82f6",
		"#6366f1",
		"#8b5cf6",
		"#ec4899",
		"#6b7280",
	];
	const customColor = $derived(!colorPresets.includes(value.toLowerCase()));
</script>

<div class="flex flex-wrap items-center gap-2">
	<div class="contents" role="radiogroup" aria-label={m.instance_color()}>
		{#each colorPresets as preset (preset)}
			{@const active = value.toLowerCase() === preset}
			<button
				type="button"
				role="radio"
				aria-checked={active}
				aria-label={preset}
				title={preset}
				class={[
					"flex size-7 cursor-pointer items-center justify-center rounded-full transition-transform hover:scale-110 active:scale-95",
					active && "ring-base-content/50 ring-offset-base-200 ring-2 ring-offset-2",
				]}
				style="background-color: {preset}; color: {getContrastColor(preset)};"
				onclick={() => (value = preset)}
			>
				{#if active}<Icon icon={CheckIcon} size={14} />{/if}
			</button>
		{/each}
	</div>
	<label
		class={[
			"relative flex size-7 cursor-pointer items-center justify-center rounded-full transition-transform hover:scale-110",
			customColor && "ring-base-content/50 ring-offset-base-200 ring-2 ring-offset-2",
		]}
		style={customColor
			? `background-color: ${value}; color: ${getContrastColor(value)};`
			: "background: conic-gradient(#ef4444, #f59e0b, #10b981, #06b6d4, #6366f1, #ec4899, #ef4444);"}
		title={m.instance_color_custom()}
	>
		{#if customColor}<Icon icon={CheckIcon} size={14} />{/if}
		<input
			type="color"
			class="absolute inset-0 size-full cursor-pointer opacity-0"
			aria-label={m.instance_color_custom()}
			bind:value
		/>
	</label>
</div>
