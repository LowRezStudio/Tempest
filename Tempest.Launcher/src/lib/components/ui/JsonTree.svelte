<script lang="ts">
	import { ChevronDownIcon, ChevronRightIcon } from "@hugeicons/core-free-icons";
	import Icon from "$lib/components/ui/Icon.svelte";
	import JsonTree from "./JsonTree.svelte";

	interface Props {
		value: unknown;
		name?: string;
		depth?: number;
		defaultExpandDepth?: number;
		isLast?: boolean;
	}

	let { value, name, depth = 0, defaultExpandDepth = 2, isLast = true }: Props = $props();

	const isArray = $derived(Array.isArray(value));
	const isContainer = $derived(value !== null && typeof value === "object");

	let expanded = $state(false);
	let initialized = false;

	$effect(() => {
		if (!initialized) {
			initialized = true;
			expanded = depth < defaultExpandDepth;
		}
	});

	const entries = $derived.by((): Array<[string, unknown]> => {
		if (!isContainer) return [];
		if (Array.isArray(value)) {
			return value.map((item, idx) => [String(idx), item]);
		}
		return Object.entries(value as Record<string, unknown>);
	});

	const openBrace = $derived(isArray ? "[" : "{");
	const closeBrace = $derived(isArray ? "]" : "}");
	const comma = $derived(isLast ? "" : ",");
	const countLabel = $derived(
		isArray
			? entries.length === 1
				? "1 item"
				: `${entries.length} items`
			: entries.length === 1
				? "1 key"
				: `${entries.length} keys`,
	);

	function toggle(event: MouseEvent): void {
		event.stopPropagation();
		expanded = !expanded;
	}
</script>

{#if isContainer}
	<div class="json-node font-mono text-[12px] leading-[16px]">
		{#if entries.length === 0}
			<div class="flex items-center gap-1 pl-3">
				{#if name !== undefined}
					<span class="text-primary">{JSON.stringify(name)}</span><span
						class="text-base-content/50">:</span
					>
				{/if}
				<span class="text-base-content/60">{openBrace}{closeBrace}{comma}</span>
			</div>
		{:else}
			<button
				type="button"
				onclick={toggle}
				aria-expanded={expanded}
				class="hover:bg-base-content/5 flex w-full cursor-pointer items-center gap-0.5 text-left"
			>
				<Icon
					icon={expanded ? ChevronDownIcon : ChevronRightIcon}
					size={11}
					class="text-base-content/45 shrink-0"
				/>
				{#if name !== undefined}
					<span class="text-primary">{JSON.stringify(name)}</span><span
						class="text-base-content/50 mr-1">:</span
					>
				{/if}
				<span class="text-base-content/60">{openBrace}</span>
				{#if !expanded}
					<span class="text-base-content/45 mx-1 text-[11px]">{countLabel}</span>
					<span class="text-base-content/60">{closeBrace}{comma}</span>
				{/if}
			</button>

			{#if expanded}
				<div class="border-base-content/10 ml-1.5 border-l pl-2">
					{#each entries as [key, child], idx (key)}
						<JsonTree
							value={child}
							name={isArray ? undefined : key}
							depth={depth + 1}
							{defaultExpandDepth}
							isLast={idx === entries.length - 1}
						/>
					{/each}
				</div>
				<div class="text-base-content/60 pl-3">{closeBrace}{comma}</div>
			{/if}
		{/if}
	</div>
{:else}
	<div class="pl-3 font-mono text-[12px] leading-[16px] break-all whitespace-pre-wrap">
		{#if name !== undefined}
			<span class="text-primary">{JSON.stringify(name)}</span><span
				class="text-base-content/50 mr-1">:</span
			>
		{/if}
		{#if typeof value === "string"}
			<span class="text-success">{JSON.stringify(value)}</span>
		{:else if typeof value === "number"}
			<span class="text-info">{value}</span>
		{:else if typeof value === "boolean"}
			<span class="text-warning">{String(value)}</span>
		{:else if value === null}
			<span class="text-base-content/50 italic">null</span>
		{:else}
			<span class="text-base-content/70">{String(value)}</span>
		{/if}
		{#if !isLast}<span class="text-base-content/50">,</span>{/if}
	</div>
{/if}
