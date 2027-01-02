<script lang="ts">
	import JsonTree from "./JsonTree.svelte";

	const ENTRY_LIMIT = 100;

	interface Props {
		value: unknown;
		name?: string;
		depth?: number;
		defaultExpandDepth?: number;
		expandSignal?: number;
		isLast?: boolean;
	}

	let {
		value,
		name,
		depth = 0,
		defaultExpandDepth = 2,
		expandSignal = 0,
		isLast = true,
	}: Props = $props();

	const isArray = $derived(Array.isArray(value));
	const isContainer = $derived(value !== null && typeof value === "object");

	let expandedOverride = $state<{ signal: number; value: boolean } | null>(null);
	let showAll = $state(false);

	const expanded = $derived(
		expandedOverride?.signal === expandSignal
			? expandedOverride.value
			: depth < defaultExpandDepth,
	);

	const entries = $derived.by((): Array<[string, unknown]> => {
		if (!isContainer || !expanded) return [];
		if (Array.isArray(value)) {
			return value.map((item, idx) => [String(idx), item]);
		}
		return Object.entries(value as Record<string, unknown>);
	});

	const visibleEntries = $derived(
		showAll || entries.length <= ENTRY_LIMIT ? entries : entries.slice(0, ENTRY_LIMIT),
	);
	const hiddenCount = $derived(entries.length - visibleEntries.length);

	const collapsedCount = $derived.by(() => {
		if (!isContainer || expanded) return 0;
		if (Array.isArray(value)) return value.length;
		return Object.keys(value as Record<string, unknown>).length;
	});

	const openBrace = $derived(isArray ? "[" : "{");
	const closeBrace = $derived(isArray ? "]" : "}");
	const comma = $derived(isLast ? "" : ",");

	function countLabel(count: number): string {
		if (isArray) return count === 1 ? "1 item" : `${count} items`;
		return count === 1 ? "1 key" : `${count} keys`;
	}

	function toggle(event: MouseEvent): void {
		event.stopPropagation();
		expandedOverride = { signal: expandSignal, value: !expanded };
	}

	function isObject(item: unknown): boolean {
		return item !== null && typeof item === "object";
	}
</script>

{#if isContainer}
	<div class="json-node font-mono text-[12px] leading-[16px]">
		{#if !expanded && collapsedCount === 0}
			<div class="flex items-center gap-1 pl-3">
				{#if name !== undefined}
					<span class="text-primary">{JSON.stringify(name)}</span><span
						class="text-base-content/50">:</span
					>
				{/if}
				<span class="text-base-content/60">{openBrace}{closeBrace}{comma}</span>
			</div>
		{:else if expanded && entries.length === 0}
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
				<svg
					class={[
						"text-base-content/45 h-[11px] w-[11px] shrink-0",
						expanded && "rotate-90",
					]}
					viewBox="0 0 12 12"
					fill="none"
					aria-hidden="true"
				>
					<path
						d="M4.5 2.5L8 6L4.5 9.5"
						stroke="currentColor"
						stroke-width="1.5"
						stroke-linecap="round"
						stroke-linejoin="round"
					/>
				</svg>
				{#if name !== undefined}
					<span class="text-primary">{JSON.stringify(name)}</span><span
						class="text-base-content/50 mr-1">:</span
					>
				{/if}
				<span class="text-base-content/60">{openBrace}</span>
				{#if !expanded}
					<span class="text-base-content/45 mx-1 text-[11px]"
						>{countLabel(collapsedCount)}</span
					>
					<span class="text-base-content/60">{closeBrace}{comma}</span>
				{/if}
			</button>

			{#if expanded}
				<div class="border-base-content/10 ml-1.5 border-l pl-2">
					{#each visibleEntries as [key, child], idx (key)}
						{#if isObject(child)}
							<JsonTree
								value={child}
								name={isArray ? undefined : key}
								depth={depth + 1}
								{defaultExpandDepth}
								{expandSignal}
								isLast={idx === entries.length - 1}
							/>
						{:else}
							<div
								class="pl-3 font-mono text-[12px] leading-[16px] break-all whitespace-pre-wrap"
							>
								{#if !isArray}
									<span class="text-primary">{JSON.stringify(key)}</span><span
										class="text-base-content/50 mr-1">:</span
									>
								{/if}
								{#if typeof child === "string"}
									<span class="text-success">{JSON.stringify(child)}</span>
								{:else if typeof child === "number"}
									<span class="text-info">{child}</span>
								{:else if typeof child === "boolean"}
									<span class="text-warning">{String(child)}</span>
								{:else if child === null}
									<span class="text-base-content/50 italic">null</span>
								{:else}
									<span class="text-base-content/70">{String(child)}</span>
								{/if}
								{#if idx < entries.length - 1}<span class="text-base-content/50"
										>,</span
									>{/if}
							</div>
						{/if}
					{/each}
					{#if hiddenCount > 0}
						<button
							type="button"
							onclick={(e) => {
								e.stopPropagation();
								showAll = true;
							}}
							class="text-base-content/50 hover:text-base-content cursor-pointer pl-3 text-[11px] underline decoration-dotted"
						>
							… {hiddenCount} more
						</button>
					{/if}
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
