<script lang="ts">
	import { page } from "$app/state";
	import { Tooltip } from "bits-ui";
	import { getContrastColor } from "$lib/utils/color";
	import type { Snippet } from "svelte";

	interface Props {
		href: string;
		children: Snippet;
		label: string;
		active?: boolean;
		circle?: boolean;
		color?: string;
		onpointerdown?: (e: PointerEvent) => void;
	}

	let { href, children, label, active, circle, color, onpointerdown }: Props = $props();

	let isActive = $derived(active ?? page.url.pathname === href);
</script>

<Tooltip.Root delayDuration={150} disableHoverableContent>
	<Tooltip.Trigger>
		{#snippet child({ props })}
			<a
				{...props}
				{href}
				{onpointerdown}
				class:rounded-full={circle}
				class="btn btn-square"
				class:btn-primary={isActive && !color}
				class:btn-ghost={!isActive && !color}
				style={color
					? `background-color: ${isActive ? color : `color-mix(in srgb, ${color} 15%, transparent)`}; border-color: ${isActive ? "white" : color}; color: ${isActive ? getContrastColor(color) : color};`
					: ""}
				aria-label={label}
			>
				{@render children()}
			</a>
		{/snippet}
	</Tooltip.Trigger>
	<Tooltip.Portal>
		<Tooltip.Content
			side="right"
			sideOffset={6}
			class="bg-base-300 text-base-content border-base-content/12 popover-animate rounded-field z-50 border px-2.5 py-1.5 text-xs font-semibold shadow-lg"
		>
			{label}
		</Tooltip.Content>
	</Tooltip.Portal>
</Tooltip.Root>
