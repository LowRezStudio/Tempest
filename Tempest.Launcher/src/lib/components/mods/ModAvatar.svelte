<script lang="ts">
	import { BoxIcon } from "@hugeicons/core-free-icons";
	import Icon, { type IconData } from "$lib/components/ui/Icon.svelte";

	interface Props {
		src?: string | null;
		alt?: string;
		size?: number;
		tone?: "default" | "primary" | "error" | "warning";
		fallbackIcon?: IconData;
		class?: string;
	}

	let {
		src,
		alt = "",
		size = 40,
		tone = "default",
		fallbackIcon = BoxIcon,
		class: className = "",
	}: Props = $props();

	let failedSrc = $state<string>();

	const toneClasses: Record<NonNullable<Props["tone"]>, string> = {
		default: "bg-base-300 text-base-content/60 border-base-content/10",
		primary: "bg-primary/12 text-primary border-primary/25",
		error: "bg-error/12 text-error border-error/25",
		warning: "bg-warning/12 text-warning border-warning/25",
	};

	const showImage = $derived(!!src && failedSrc !== src);
	const iconSize = $derived(Math.max(14, Math.round(size * 0.48)));
</script>

<div
	class={[
		"flex shrink-0 items-center justify-center overflow-hidden rounded-xl border",
		showImage ? "bg-base-300 border-base-content/10" : toneClasses[tone],
		className,
	]}
	style:width={`${size}px`}
	style:height={`${size}px`}
>
	{#if showImage && src}
		<img
			{src}
			{alt}
			draggable="false"
			decoding="async"
			class="size-full object-cover"
			onerror={() => (failedSrc = src)}
		/>
	{:else}
		<Icon icon={fallbackIcon} size={iconSize} />
	{/if}
</div>
