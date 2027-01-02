<script lang="ts">
	import {
		CheckIcon,
		ChevronDownIcon,
		ChevronRightIcon,
		CopyIcon,
	} from "@hugeicons/core-free-icons";
	import { onMount, tick } from "svelte";
	import { SvelteSet } from "svelte/reactivity";
	import Icon from "$lib/components/ui/Icon.svelte";
	import JsonTree from "$lib/components/ui/JsonTree.svelte";
	import { m } from "$lib/paraglide/messages";
	import { openTextContextMenu } from "$lib/platform/context-menu";
	import { ansiRuns, normalizeLine, type AnsiRun } from "$lib/utils/ansi";
	import {
		parseLogJson,
		rawLogText,
		summarizeJson,
		type ParsedLogJson,
	} from "$lib/utils/json-log";
	import type { ProcessLog } from "$lib/types/process";

	interface Props {
		logs: ReadonlyArray<ProcessLog>;
		showPrefix?: boolean;
	}

	let { logs, showPrefix = true }: Props = $props();

	/** Slack below the last line that still counts as "following the output". */
	const PIN_SLACK = 32;
	const PREFIX_COLORS: Record<string, string> = {
		launch: "text-primary",
		rigby: "text-accent",
		"rigby-queue": "text-info",
		mods: "text-success",
		setup: "text-warning",
	};

	interface ParsedEntry {
		log: ProcessLog;
		runs: AnsiRun[];
		json: ParsedLogJson | null;
		summary: string;
	}

	let viewport = $state<HTMLDivElement>();
	const expandedIds = new SvelteSet<number>();
	let copiedId = $state<number | null>(null);
	let copyTimer: ReturnType<typeof setTimeout> | undefined;

	let pinned = true;
	let previousScrollTop = 0;

	const parsedEntries = $derived.by((): ParsedEntry[] => {
		return logs.map((log) => {
			const normalized = normalizeLine(log.line);
			const runs = ansiRuns(normalized);
			const plain = runs.map((run) => run.text).join("");
			const json = parseLogJson(plain);
			const summary = json
				? json.prefix
					? `${json.prefix} ${summarizeJson(json.value)}`
					: summarizeJson(json.value)
				: "";
			return { log, runs, json, summary };
		});
	});

	const rawById = $derived.by(() => {
		const map = new Map<number, string>();
		for (const log of logs) {
			map.set(log.id, rawLogText(log, showPrefix));
		}
		return map;
	});

	function prefixColor(source: string): string {
		return PREFIX_COLORS[source] ?? "text-base-content/60";
	}

	function toggleEntry(id: number): void {
		if (window.getSelection()?.toString()) return;
		if (expandedIds.has(id)) expandedIds.delete(id);
		else expandedIds.add(id);
	}

	async function copySingle(event: MouseEvent, log: ProcessLog): Promise<void> {
		event.stopPropagation();
		try {
			await navigator.clipboard.writeText(rawLogText(log, showPrefix));
			copiedId = log.id;
			if (copyTimer) clearTimeout(copyTimer);
			copyTimer = setTimeout(() => {
				copiedId = null;
			}, 1500);
		} catch (error) {
			console.error("Failed to copy log:", error);
		}
	}

	function selectedRawLogs(): string | null {
		const selection = window.getSelection();
		if (!selection || selection.rangeCount === 0 || selection.isCollapsed || !viewport) {
			return null;
		}
		const range = selection.getRangeAt(0);
		const rows = viewport.querySelectorAll<HTMLElement>("[data-log-id]");
		const matched: string[] = [];

		for (const row of rows) {
			if (!range.intersectsNode(row)) continue;
			const id = Number(row.dataset.logId);
			const raw = rawById.get(id);
			if (raw !== undefined) matched.push(raw);
		}

		if (matched.length === 0) return null;
		return matched.join("\n");
	}

	function handleCopyEvent(event: ClipboardEvent): void {
		const raw = selectedRawLogs();
		if (raw === null || !event.clipboardData) return;
		event.preventDefault();
		event.clipboardData.setData("text/plain", raw);
	}

	async function handleContextMenu(event: MouseEvent): Promise<void> {
		const action = await openTextContextMenu(event, { canSelectAll: logs.length > 0 });
		if (!action || !viewport) return;

		if (action === "selectAll") {
			const selection = window.getSelection();
			selection?.selectAllChildren(viewport);
			const allRaw = logs.map((log) => rawLogText(log, showPrefix)).join("\n");
			try {
				await navigator.clipboard.writeText(allRaw);
			} catch (error) {
				console.error("Failed to copy logs:", error);
			}
			return;
		}

		const raw = selectedRawLogs();
		const text = raw ?? window.getSelection()?.toString() ?? "";
		if (!text) return;
		try {
			await navigator.clipboard.writeText(text);
		} catch (error) {
			console.error("Failed to copy logs:", error);
		}
	}

	function handleScroll(): void {
		const element = viewport;
		if (!element) return;
		const scrollTop = element.scrollTop;
		const atBottom = element.scrollHeight - scrollTop - element.clientHeight <= PIN_SLACK;
		if (scrollTop < previousScrollTop) pinned = false;
		else if (scrollTop > previousScrollTop && atBottom) pinned = true;
		previousScrollTop = scrollTop;
	}

	async function scrollToBottom(): Promise<void> {
		await tick();
		const element = viewport;
		if (!element || !pinned) return;
		element.scrollTop = element.scrollHeight;
		previousScrollTop = element.scrollTop;
		requestAnimationFrame(() => {
			if (!pinned || viewport !== element) return;
			element.scrollTop = element.scrollHeight;
			previousScrollTop = element.scrollTop;
		});
	}

	$effect(() => {
		void logs.length;
		if (pinned) void scrollToBottom();
	});

	onMount(() => () => {
		if (copyTimer) clearTimeout(copyTimer);
	});
</script>

<div class="bg-base-300 flex h-full min-h-0 flex-col font-mono text-[12px]">
	<div
		bind:this={viewport}
		onscroll={handleScroll}
		oncopy={handleCopyEvent}
		oncontextmenu={handleContextMenu}
		tabindex="-1"
		class="min-h-0 flex-1 overflow-x-hidden overflow-y-auto overscroll-contain select-text"
		role="log"
		aria-live="off"
	>
		{#each parsedEntries as entry (entry.log.id)}
			{@const isExpanded = expandedIds.has(entry.log.id)}
			{@const source = entry.log.source ?? ""}
			<div
				data-log-id={entry.log.id}
				class={[
					"log-row border-base-content/5 border-b",
					entry.log.error ? "bg-error/5" : "",
				]}
			>
				<div
					role="button"
					tabindex="0"
					aria-expanded={isExpanded}
					onclick={() => toggleEntry(entry.log.id)}
					onkeydown={(e) => {
						if (e.key === "Enter" || e.key === " ") {
							e.preventDefault();
							toggleEntry(entry.log.id);
						}
					}}
					class="group hover:bg-base-content/5 flex cursor-pointer items-center gap-1 px-1.5 py-px leading-[18px]"
				>
					<Icon
						icon={isExpanded ? ChevronDownIcon : ChevronRightIcon}
						size={12}
						class="text-base-content/40 shrink-0"
					/>
					{#if showPrefix && source}
						<span class="shrink-0 {prefixColor(source)}">[{source}]</span>
					{/if}
					{#if entry.json}
						<span class="text-info/80 shrink-0 text-[10px] font-semibold tracking-wide">
							JSON
						</span>
					{/if}
					<span
						class={[
							"min-w-0 flex-1 truncate",
							entry.log.error ? "text-error" : "text-base-content/90",
						]}
					>
						{#if entry.json}
							{entry.summary}
						{:else}
							{#each entry.runs as run}<span class={run.cls}>{run.text}</span>{/each}
						{/if}
					</span>
					<button
						type="button"
						class="hover:bg-base-content/10 text-base-content/60 hover:text-base-content flex h-4 w-4 shrink-0 cursor-pointer items-center justify-center rounded opacity-0 transition-opacity group-hover:opacity-100 focus:opacity-100"
						title={m.common_copy()}
						aria-label={m.common_copy()}
						onclick={(e) => copySingle(e, entry.log)}
					>
						{#if copiedId === entry.log.id}
							<Icon icon={CheckIcon} size={11} class="text-success" />
						{:else}
							<Icon icon={CopyIcon} size={11} />
						{/if}
					</button>
				</div>

				{#if isExpanded}
					<div class="bg-base-200/40 overflow-x-auto pr-2 pb-1 pl-5">
						{#if entry.json}
							{#if entry.json.prefix}
								<div class="text-base-content/80 break-all whitespace-pre-wrap">
									{entry.json.prefix}
								</div>
							{/if}
							<JsonTree value={entry.json.value} defaultExpandDepth={2} />
						{:else}
							<div
								class="log-body break-words whitespace-pre-wrap"
								class:text-error={entry.log.error}
							>
								{#each entry.runs as run}<span class={run.cls}>{run.text}</span
									>{/each}
							</div>
						{/if}
					</div>
				{/if}
			</div>
		{/each}
	</div>
</div>

<style>
	.log-row {
		content-visibility: auto;
		contain-intrinsic-size: auto 20px;
	}

	.log-body {
		line-height: 17px;
		line-break: anywhere;
	}

	/* The ANSI palette follows the active theme, with bright colors reusing normal slots. */
	:global(.ansi-fg-0) {
		color: color-mix(in oklab, var(--color-base-content) 60%, transparent);
	}
	:global(.ansi-fg-1) {
		color: var(--color-error);
	}
	:global(.ansi-fg-2) {
		color: var(--color-success);
	}
	:global(.ansi-fg-3) {
		color: var(--color-warning);
	}
	:global(.ansi-fg-4) {
		color: var(--color-primary);
	}
	:global(.ansi-fg-5) {
		color: color-mix(in oklab, var(--color-primary) 55%, var(--color-error));
	}
	:global(.ansi-fg-6) {
		color: var(--color-info);
	}
	:global(.ansi-fg-7) {
		color: var(--color-base-content);
	}
	:global(.ansi-bold) {
		font-weight: 600;
	}
	:global(.ansi-dim) {
		opacity: 0.6;
	}
	:global(.ansi-italic) {
		font-style: italic;
	}
	:global(.ansi-underline) {
		text-decoration: underline;
	}
	:global(.ansi-strike) {
		text-decoration: line-through;
	}
</style>
