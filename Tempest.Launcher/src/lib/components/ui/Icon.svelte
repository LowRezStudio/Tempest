<script lang="ts" module>
	import type { IconSvgElement } from "@hugeicons/svelte";

	export type IconData = IconSvgElement;
</script>

<script lang="ts">
	import { HugeiconsIcon } from "@hugeicons/svelte";
	import type { ClassValue } from "svelte/elements";

	interface Props {
		icon: IconData;
		size?: number | string;
		color?: string;
		strokeWidth?: number;
		class?: ClassValue;
	}

	let {
		icon,
		size = 24,
		color = "currentColor",
		strokeWidth = 1.75,
		class: className,
	}: Props = $props();

	function toClassString(value: unknown): string {
		if (!value) return "";
		if (typeof value === "string") return value;
		if (Array.isArray(value)) return value.map(toClassString).filter(Boolean).join(" ");
		if (typeof value === "object") {
			return Object.entries(value)
				.filter(([, enabled]) => !!enabled)
				.map(([name]) => name)
				.join(" ");
		}
		return "";
	}

	const resolvedClass = $derived(toClassString(className));
</script>

{#key icon}
	<HugeiconsIcon {icon} {size} {color} {strokeWidth} class={resolvedClass} aria-hidden="true" />
{/key}
