<script lang="ts">
	import { page } from "$app/state";
	import { Tooltip } from "bits-ui";
	import { theme } from "$lib/stores/settings.svelte";
	import { getContrastColor, getInstanceColor } from "$lib/utils/color";
	import type { Instance } from "$lib/types/instance";

	interface Props {
		instance: Instance;
		href: string;
		active?: boolean;
		onpointerdown?: (e: PointerEvent) => void;
	}

	let { instance, href, active, onpointerdown }: Props = $props();

	let isActive = $derived(active ?? page.url.pathname === href);
	let color = $derived(getInstanceColor(instance));
	let contrast = $derived(getContrastColor(color));
	let muted = $derived(`color-mix(in oklab, ${color} 60%, var(--color-base-content))`);
	let label = $derived(instance.label?.trim() || "?");
	let version = $derived(instance.version?.trim() || "");

	// The legacy skin paints these as the home page's colour tiles; every other
	// theme keeps the plain button.
	let tile = $derived(theme.value === "legacy");

	let style = $derived(
		tile
			? `background-color: ${color}; color: ${contrast};`
			: isActive
				? `background-color: ${muted}; color: ${contrast};`
				: `color: ${muted};`,
	);
</script>

<Tooltip.Root delayDuration={150} disableHoverableContent>
	<Tooltip.Trigger>
		{#snippet child({ props })}
			<a
				{...props}
				{href}
				{onpointerdown}
				class="btn btn-square"
				class:btn-active={isActive}
				data-instance-tile={tile ? "" : undefined}
				{style}
				aria-label={instance.label}
			>
				<span
					class="max-w-full truncate px-0.5 text-[10px] leading-none font-bold tracking-tight tabular-nums"
				>
					{#if version}
						{version}
					{:else}
						{(label[0] ?? "?").toUpperCase()}
					{/if}
				</span>
			</a>
		{/snippet}
	</Tooltip.Trigger>
	<Tooltip.Portal>
		<Tooltip.Content
			side="right"
			sideOffset={6}
			class="bg-base-300 text-base-content border-base-content/12 popover-animate rounded-field z-50 flex items-center gap-1.5 border px-2.5 py-1.5 text-xs font-semibold shadow-lg"
		>
			<span>{instance.label}</span>
			{#if instance.version}
				<span class="text-base-content/60 font-medium tabular-nums">
					· v{instance.version}
				</span>
			{/if}
		</Tooltip.Content>
	</Tooltip.Portal>
</Tooltip.Root>
